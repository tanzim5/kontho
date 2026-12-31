// A small C interface over llama.cpp: load a model, continue a prompt, stop. Everything Kontho's language features need.
#include "ggml-backend.h"
#include "llama.h"
#include <cstring>
#include <list>
#include <string>
#include <vector>
#ifdef _WIN32
#define API extern "C" __declspec(dllexport)
#else
#define API extern "C" __attribute__((visibility("default")))
#endif

namespace {
struct Saved { std::string prefix; std::vector<uint8_t> state; int n; };
struct Llm { llama_model * model = nullptr; llama_context * ctx = nullptr; const llama_vocab * vocab = nullptr; llama_batch_ext * batch = nullptr; std::list<Saved> saved; std::string device; };

std::vector<llama_token> tokens(const Llm & l, const char * s, int n, bool special) {
    std::vector<llama_token> t(n + 8);
    int k = llama_tokenize(l.vocab, s, n, t.data(), (int) t.size(), false, special);
    if (k < 0) { t.resize(-k); k = llama_tokenize(l.vocab, s, n, t.data(), (int) t.size(), false, special); }
    t.resize(k > 0 ? k : 0);
    return t;
}
int feed(Llm & l, const std::vector<llama_token> & t, int & pos, bool want_logits, const volatile int * stop) {
    const int step = (int) llama_n_batch(l.ctx);
    for (size_t i = 0; i < t.size(); i += step) {
        if (stop && *stop) return 2;
        llama_batch_ext_clear(l.batch);
        const size_t end = i + step < t.size() ? i + step : t.size();
        for (size_t j = i; j < end; j++) {
            const int32_t k = llama_batch_ext_add_token(l.batch, 0, t[j]);
            if (k < 0) return -1;
            const llama_pos p = pos++;
            llama_batch_ext_set_pos(l.batch, k, &p);
            if (want_logits && j + 1 == t.size()) llama_batch_ext_set_output_logits(l.batch, k, true);
        }
        if (int r = llama_process(l.ctx, LLAMA_PROCESS_TYPE_DECODE, l.batch)) return r;
    }
    return 0;
}
}

// mode: 0 choose, 1 processor only, 2 graphics card only. `need` is the memory the model wants on a graphics card.
API void * kllm_load(const char * dir, const char * path, int mode, int threads, int n_ctx, uint64_t need) {
    llama_log_set([](ggml_log_level lv, const char * t, void *) { if (lv >= GGML_LOG_LEVEL_ERROR) fputs(t, stderr); }, nullptr);
    ggml_backend_load_all_from_path(dir);
    llama_backend_init();
    ggml_backend_dev_t pick[2] = { nullptr, nullptr };
    if (mode != 1) {
        size_t best = 0;
        for (size_t i = 0; i < ggml_backend_dev_count(); i++) {
            auto d = ggml_backend_dev_get(i);
            const auto type = ggml_backend_dev_type(d);
            // Integrated graphics share the processor's memory and are often slower than it: use them only when asked to.
            if (type != GGML_BACKEND_DEVICE_TYPE_GPU && !(mode == 2 && type == GGML_BACKEND_DEVICE_TYPE_IGPU)) continue;
            size_t free = 0, total = 0;
            ggml_backend_dev_memory(d, &free, &total);
            if ((mode == 2 || free > need) && free >= best) { best = free; pick[0] = d; }
        }
    }
    auto open = [&]() -> Llm * {
        auto mp = llama_model_default_params();
        mp.devices = pick;
        mp.n_gpu_layers = pick[0] ? -1 : 0;
        auto l = new Llm;
        l->model = llama_model_load_from_file(path, mp);
        if (!l->model) { delete l; return nullptr; }
        l->vocab = llama_model_get_vocab(l->model);
        auto cp = llama_context_default_params();
        cp.n_ctx = n_ctx; cp.n_batch = 512; cp.n_ubatch = 512; cp.n_seq_max = 1; cp.n_threads = threads; cp.n_threads_batch = threads; cp.no_perf = true;
        l->ctx = llama_init_from_model(l->model, cp);
        if (!l->ctx) { llama_model_free(l->model); delete l; return nullptr; }
        l->batch = llama_batch_ext_init(l->ctx);
        l->device = pick[0] ? ggml_backend_dev_description(pick[0]) : "Processor";
        return l;
    };
    auto l = open();
    if (!l && pick[0] && mode == 0) { pick[0] = nullptr; l = open(); } // the card said no: the processor always works
    return l;
}
API const char * kllm_device(void * h) { return ((Llm *) h)->device.c_str(); }
API int kllm_count(void * h, const char * s, int n) { return (int) tokens(*(Llm *) h, s, n, false).size(); }

// Continues prefix + body + suffix. Control tokens are honoured in prefix and suffix only, so nothing in the body can pose as one.
// `piece` gets raw bytes and returns non-zero to stop. Returns the number of tokens written, or a negative number.
API int kllm_run(void * h, const char * prefix, int np, const char * body, int nb, const char * suffix, int ns, int max_tokens, float temp,
                 int (*piece)(const char *, int, void *), void * user, const volatile int * stop) {
    auto & l = *(Llm *) h;
    auto mem = llama_get_memory(l.ctx);
    llama_memory_clear(mem, true);
    int pos = 0;
    const std::string pre(prefix, np);
    // The instructions are the same every time: keep the model's state after reading them.
    bool hit = false;
    for (auto it = l.saved.begin(); it != l.saved.end(); ++it) if (it->prefix == pre) {
        if (llama_state_seq_set_data(l.ctx, it->state.data(), it->state.size(), 0)) { pos = it->n; l.saved.splice(l.saved.begin(), l.saved, it); hit = true; }
        else { l.saved.erase(it); llama_memory_clear(mem, true); }
        break;
    }
    auto b = tokens(l, body, nb, false), s = tokens(l, suffix, ns, true);
    if (!hit) {
        auto p = tokens(l, prefix, np, true);
        if (p.size() + b.size() + s.size() + 16 > llama_n_ctx(l.ctx)) return -10;
        if (feed(l, p, pos, false, stop)) return stop && *stop ? 0 : -1;
        Saved sv { pre, std::vector<uint8_t>(llama_state_seq_get_size(l.ctx, 0)), pos };
        if (llama_state_seq_get_data(l.ctx, sv.state.data(), sv.state.size(), 0)) { l.saved.push_front(std::move(sv)); if (l.saved.size() > 4) l.saved.pop_back(); }
    }
    b.insert(b.end(), s.begin(), s.end());
    const int room = (int) llama_n_ctx(l.ctx) - pos - (int) b.size() - 1;
    if (room < 16) return -10;
    if (feed(l, b, pos, true, stop)) return stop && *stop ? 0 : -1;
    if (max_tokens > room) max_tokens = room;

    auto smp = llama_sampler_chain_init(llama_sampler_chain_default_params());
    if (temp > 0) {
        llama_sampler_chain_add(smp, llama_sampler_init_top_k(40));
        llama_sampler_chain_add(smp, llama_sampler_init_min_p(0.05f, 1));
        llama_sampler_chain_add(smp, llama_sampler_init_temp(temp));
        llama_sampler_chain_add(smp, llama_sampler_init_dist(7));
    } else llama_sampler_chain_add(smp, llama_sampler_init_greedy());
    int n = 0;
    std::vector<llama_token> one(1);
    char buf[256];
    while (n < max_tokens && !(stop && *stop)) {
        const llama_token t = llama_sampler_sample(smp, l.ctx, -1);
        if (llama_vocab_is_eog(l.vocab, t)) break;
        const int k = llama_token_to_piece(l.vocab, t, buf, sizeof buf, 0, false);
        n++;
        if (k > 0 && piece(buf, k, user)) break;
        one[0] = t;
        if (feed(l, one, pos, true, stop)) break;
    }
    llama_sampler_free(smp);
    return n;
}
API void kllm_free(void * h) { auto l = (Llm *) h; llama_batch_ext_free(l->batch); llama_free(l->ctx); llama_model_free(l->model); delete l; }
