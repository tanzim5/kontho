<img src="docs/icon.svg" width="96" alt="">

# Kontho

Voice dictation for Windows that runs entirely on your computer. Hold **Ctrl + Win**, speak, let go: the words are typed wherever your cursor is. English and Bengali work right after installing.

**[Download for Windows](https://github.com/tanzim5/kontho/releases/latest)** · [Privacy policy](PRIVACY.md) · made by [@tanzim31](https://x.com/tanzim31)

It also keeps a searchable clipboard history, takes meeting notes that tell speakers apart, and can rewrite or summarise text with its own language model. No account, no server, no other program.

![The main window](docs/home.png)

The voice bar has two looks, bars or liquid light, in any colour. Both are drawn in code.

![The voice bar in six colours](docs/bar.png)

![Choosing the look, colours and theme](docs/looks.png)

## Install

You need 64-bit Windows 10 or 11. No graphics card is needed: Kontho uses what your processor offers, down to plain SSE2, and without a graphics chip the voice bar shows the simple bars.

Download the setup file from [Releases](https://github.com/tanzim5/kontho/releases/latest) and open it. It installs for your user only and asks for no administrator rights. The file is not signed with a paid certificate, so Windows may say "Windows protected your PC". If you got it from this page, choose **More info**, then **Run anyway**. The SHA-256 sum of the file is on the release page.

## How it works

- Speech recognition is [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR), linked into the app as native Rust. English and Bengali come in the installer; the other languages are optional downloads.
- Rambling is taken out by a 32 KB model of Kontho's own plus rules, in under a millisecond. English for now.
- The language model ("AI writer") is optional and runs inside Kontho, on the graphics card (Vulkan) if it has room and otherwise on the processor. The helper process that holds it closes after five idle minutes, which frees the memory.

Kontho goes online only for: models you choose to download (more speech languages 30 to 40 MB each, language model 1.3 or 2.7 GB, speaker model 29 MB; all checked against fixed SHA-256 sums) and calendar addresses you add yourself.

## Use

| Keys | What happens |
|---|---|
| Hold Ctrl+Win | Dictate |
| Tap Ctrl+Win twice, or Ctrl+Win+Space | Hands-free; press again to finish |
| Esc | Cancel |
| Hold Ctrl+Alt+Win | Say what to do with the selected text |
| Alt+Shift+Z / Alt+Shift+X | Paste / copy the last transcript |
| Alt+Win+1 | Polish selected text |
| Alt+Win+S | Scratchpad |
| Alt+Win+M | Start or stop meeting notes |
| Alt+Win+V | Clipboard history |

All of them can be changed in Settings.

For selected text, command mode does upper/lower/title/sentence case, bullets, numbered lists, joining lines and quoting by itself. Anything else needs the language model (Settings, AI writer).

In the clipboard popup: type to search, Enter pastes, Shift+Enter pastes plain text, Ctrl+1 to 9 pastes that row, Shift+Up/Down selects several, Tab opens the actions, Ctrl+P pins, Del deletes. Clips that a password manager marks as private are never kept. Copied pictures are kept only if you turn that on in Settings, Clipboard.

## The AI writer

Two sizes of an open model by Alibaba, in the form Unsloth publishes on Hugging Face. Nothing is downloaded until you click Download in Settings, AI writer, and you need only one.

| Name | Model | Size |
|---|---|---|
| Full writer | [Qwen3.5 4B](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF) | 2.7 GB |
| Light writer (English only) | [Qwen3.5 2B](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF) | 1.3 GB |

It adds meeting summaries, free-form rewriting of selected text, and the best clean-up. Dictation, the clipboard and meeting transcripts work without it.

## Build

Needs Rust (MSVC), Node, and for the language engine CMake, Ninja and the Vulkan SDK. The first two steps are only needed once: the language engine (again when `vendor/` changes), and the English and Bengali speech models that go into the installer.

```powershell
./scripts/build-llm.ps1
./scripts/get-speech.ps1
npx @tauri-apps/cli@2 build
```

The installer lands in `src-tauri/target/release/bundle/nsis`. To build, install and start Kontho in one go, use `./scripts/ship.ps1` instead.

## Layout

| Path | |
|---|---|
| `src-tauri/src/asr.rs` | models, downloads, live and file recognition, language detection |
| `src-tauri/src/audio.rs` | microphone and system-sound capture, resampling, sounds, mute |
| `src-tauri/src/text.rs` | clean-up, lists, snippets, dictionary, styles, voice edits |
| `src-tauri/src/ramble.rs`, `train/ramble.py` | takes out rambling; how its model was trained |
| `src-tauri/src/win.rs` | global shortcuts, pasting, foreground app |
| `src-tauri/src/app.rs` | dictation state machine, windows, tray, commands |
| `src-tauri/src/llm.rs` | language model: downloads, helper process, prompts and checks on what comes back |
| `src-tauri/src/clip.rs` | clipboard history database |
| `src-tauri/src/diar.rs` | who is speaking, by voice |
| `src-tauri/src/cal.rs` | calendars (iCalendar) |
| `src-tauri/src/slides.rs` | pictures of shared slides |
| `src-tauri/src/field.rs`, `ide.rs` | text around the cursor, file names in code editors |
| `src-tauri/src/store.rs` | SQLite: settings, history, notes, meetings |
| `vendor/kontho-llm` | C++ bridge between Kontho and llama.cpp |
| `ui/hub.js`, `clips.js`, `bar.js` | main window, clipboard popup, voice bar |
| `ui/wave.js` | the voice bar as SVG bars on springs |
| `ui/light.js` | the voice bar as liquid light: one WebGL shader |
| `ui/color.js` | themes and colours |

Tests: `cargo test --lib` in `src-tauri`. For a run without a microphone, set `KONTHO_FAKE_MIC` (and `KONTHO_FAKE_SYSTEM`) to a 16 kHz mono 16-bit WAV, and `KONTHO_DATA` to a scratch folder. Set `KONTHO_DRY` as well (its value stands in for the selected text) so that a test never presses keys or touches the clipboard while someone is using the computer. In such a run, the `rehearse` command plays key presses through the real shortcut code.

If something doesn't work, `%APPDATA%\app.kontho.desktop\kontho.log` says what started, stopped or failed. It never contains what was said or typed.

## Licence

[Apache 2.0](LICENSE). Work by others that Kontho builds on is listed in [NOTICE.md](NOTICE.md).
