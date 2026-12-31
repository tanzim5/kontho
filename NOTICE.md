# Third-party work in Kontho

- **TinyASR** engine and models: Apache License 2.0. Source in `vendor/tinyasr`, unmodified. https://github.com/dkaraush/tinyasr
- **llama.cpp** and ggml: MIT. Source in `vendor/llama.cpp`, a subset of version 1.2.0, unmodified. https://github.com/ggml-org/llama.cpp
- **Qwen3.5** language models (downloaded on request, in the GGUF form published by Unsloth): Apache License 2.0.
- **WeSpeaker CAM++** speaker model (downloaded on request): Apache License 2.0. https://github.com/wenet-e2e/wespeaker
- **Microsoft Visual C++ runtime** (`msvcp140.dll`, `vcruntime140*.dll`): redistributed under the Visual Studio licence terms.
- **DisfluencySpeech** by Kyra Wang and Dorien Herremans (amaai-lab): Apache License 2.0. The text of this data set was used to train Kontho's small clean-up model (`src-tauri/src/ramble.bin`, by `train/ramble.py`); a few of its sentences are in `ramble-test.json`. https://huggingface.co/datasets/amaai-lab/DisfluencySpeech
- **Silero VAD** (included with the models): MIT.
- **EB Garamond** and **Figtree** fonts: SIL Open Font License 1.1. Licences are in `ui/fonts`.
- **Tauri** and other Rust crates: MIT or Apache 2.0; see `src-tauri/Cargo.lock` for the full list.

Kontho is an independent app. It is not affiliated with Wispr, Telegram, Anthropic or Ditto, and contains none of Wispr Flow's code or artwork and none of Ditto's code.
