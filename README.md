<img src="docs/icon.svg" width="96" alt="">

# Kontho

Voice dictation for Windows that runs entirely on your computer. Hold **Ctrl + Win**, speak, let go: the words are typed wherever your cursor is. English and Bengali work right after installing.

**[Download for Windows](https://github.com/tanzim5/kontho/releases/latest)** · [Privacy policy](PRIVACY.md) · made by [@tanzim31](https://x.com/tanzim31)

It also keeps a searchable clipboard history, takes meeting notes that tell speakers apart, and can rewrite or summarise text with its own language model. No account, no server, no other program.

![The voice bar: thin waves follow your voice while the words appear above it](docs/wave.webp)

The waves move with your voice, and the words appear as you say them. How loud your microphone is doesn't matter: the bar adjusts to it.

![The main window](docs/home.png)

## Make it yours

The voice bar has a second look, **Glow**. At rest it is one calm colour; when you speak, soft light comes up around it. Both looks come in any colour, and the app has six themes, light and dark.

![The Glow look in four colours](docs/glow.webp)

![Choosing the look, colours and theme](docs/looks.png)

When you finish speaking, Kontho types the words, only copies them so that you can paste them yourself, or does both (Settings, Dictation).

## Install

You need 64-bit Windows 10 or 11. No graphics card is needed: Kontho uses what your processor offers, down to plain SSE2. The voice bar is drawn by the processor too, in both looks.

Download the setup file from [Releases](https://github.com/tanzim5/kontho/releases/latest) and open it. It installs for your user only and asks for no administrator rights. The file is not signed with a paid certificate, so Windows may say "Windows protected your PC". If you got it from this page, choose **More info**, then **Run anyway**. The SHA-256 sum of the file is on the release page.

### On a Mac

The Mac version is new and lives on the branch `mac`. It needs macOS 14.6 or later and Apple silicon. There is no download on the release page yet: build it (below), or take the disk image from the latest run of the "Mac" workflow on GitHub.

Kontho is not signed with a paid Apple certificate, so the first time macOS refuses to open it. Go to System Settings, Privacy & Security, and choose **Open Anyway**. Kontho then shows which permissions it needs: Microphone and Accessibility. After an update macOS may ask for Accessibility again: remove Kontho from that list and add it anew. At your first meeting it asks to listen to the sound of the Mac, and if you want pictures of shared slides, to record the screen; macOS repeats that last question now and then.

## How it works

- Kontho is written in Rust. The voice bar, which is always there, is a small native window that draws itself; it needs no browser, and its clock stops when nothing moves. Only the main window and the clipboard popup are web pages, and they exist only while you use them.
- After ten minutes without dictation the speech models are put away too, and Kontho rests in about 15 MB of memory. They are back within a second when you speak.
- Speech recognition is [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR), linked into the app as native Rust. English and Bengali come in the installer; the other languages are optional downloads.
- Rambling is taken out by a 32 KB model of Kontho's own plus rules, in under a millisecond. English for now.
- The language model ("AI writer") is optional and runs inside Kontho, on the graphics card (Vulkan, or Metal on a Mac) if it has room and otherwise on the processor. The helper process that holds it closes after five idle minutes, which frees the memory.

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

All of them can be changed in Settings. On a Mac they are:

| Keys | What happens |
|---|---|
| Hold Fn | Dictate |
| Tap Fn twice, or Fn+Space | Hands-free; press again to finish |
| Esc | Cancel |
| Hold Fn+Ctrl | Say what to do with the selected text |
| Ctrl+Cmd+V / Ctrl+Cmd+C | Paste / copy the last transcript |
| Ctrl+Option+1 | Polish selected text |
| Ctrl+Option+S | Scratchpad |
| Ctrl+Option+M | Start or stop meeting notes |
| Ctrl+Option+V | Clipboard history |

If the Fn key also opens the emoji window, set "Press 🌐 key to" to "Do Nothing" in the Mac's Keyboard settings.

For selected text, command mode does upper/lower/title/sentence case, bullets, numbered lists, joining lines and quoting by itself. Anything else needs the language model (Settings, AI writer).

In the clipboard popup: type to search, Enter pastes, Shift+Enter pastes plain text, Ctrl+1 to 9 pastes that row, Shift+Up/Down selects several, Tab opens the actions, Ctrl+P pins, Del deletes. On a Mac it is Cmd instead of Ctrl, and Cmd+Delete deletes. Clips that a password manager marks as private are never kept. Copied pictures are kept only if you turn that on in Settings, Clipboard.

## The AI writer

Two sizes of an open model by Alibaba, in the form Unsloth publishes on Hugging Face. Nothing is downloaded until you click Download in Settings, AI writer, and you need only one.

| Name | Model | Size |
|---|---|---|
| Full writer | [Qwen3.5 4B](https://huggingface.co/unsloth/Qwen3.5-4B-GGUF) | 2.7 GB |
| Light writer (English only) | [Qwen3.5 2B](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF) | 1.3 GB |

It adds meeting summaries, free-form rewriting of selected text, and the best clean-up. Dictation, the clipboard and meeting transcripts work without it.

## Build

Needs a current Rust (MSVC), Node, and for the language engine CMake, Ninja and the Vulkan SDK. The first two steps are only needed once: the language engine (again when `vendor/` changes), and the English and Bengali speech models that go into the installer.

```powershell
./scripts/build-llm.ps1
./scripts/get-speech.ps1
npx @tauri-apps/cli@2 build
```

The installer lands in `src-tauri/target/release/bundle/nsis`. To build, install and start Kontho in one go, use `./scripts/ship.ps1` instead.

On a Mac you need Rust, Node, CMake, Xcode's command line tools and PowerShell (`pwsh`, only for the second step):

```sh
sh scripts/build-llm.sh
pwsh scripts/get-speech.ps1
npx @tauri-apps/cli@2 build
```

The disk image lands in `src-tauri/target/release/bundle/dmg`. `.github/workflows/mac.yml` does the same on GitHub, runs the tests on both systems, and tries the finished app with real key presses (`scripts/try-mac.sh`).

## Layout

| Path | |
|---|---|
| `src-tauri/src/asr.rs` | models, downloads, live and file recognition, language detection |
| `src-tauri/src/audio.rs` | microphone and system-sound capture, resampling, sounds, mute |
| `src-tauri/src/text.rs` | clean-up, lists, snippets, dictionary, styles, voice edits |
| `src-tauri/src/ramble.rs`, `train/ramble.py` | takes out rambling; how its model was trained |
| `src-tauri/src/win.rs`, `mac.rs`, `common.rs` | global shortcuts, pasting, foreground app: Windows, Mac, and what both share |
| `src-tauri/src/mac_sound.rs` | system sound, mute and who uses the microphone, on a Mac |
| `src-tauri/src/app.rs` | dictation state machine, windows, tray, commands |
| `src-tauri/src/llm.rs` | language model: downloads, helper process, prompts and checks on what comes back |
| `src-tauri/src/clip.rs` | clipboard history database |
| `src-tauri/src/diar.rs` | who is speaking, by voice |
| `src-tauri/src/cal.rs` | calendars (iCalendar) |
| `src-tauri/src/slides.rs` | pictures of shared slides |
| `src-tauri/src/field.rs`, `field_win.rs`, `field_mac.rs`, `ide.rs` | text around the cursor, file names in code editors |
| `src-tauri/src/store.rs` | SQLite: settings, history, notes, meetings |
| `vendor/kontho-llm` | C++ bridge between Kontho and llama.cpp |
| `src-tauri/src/bar.rs`, `bar_win.rs`, `bar_mac.rs` | the voice bar: motion, light, words, how loud the voice is; its window on each system |
| `ui/hub.js`, `clips.js` | main window, clipboard popup |
| `ui/wave.js` | the waves inside the main window |
| `ui/color.js` | themes and colours |

Tests: `cargo test --lib` in `src-tauri`. For a run without a microphone, set `KONTHO_FAKE_MIC` (and `KONTHO_FAKE_SYSTEM`) to a 16 kHz mono 16-bit WAV, and `KONTHO_DATA` to a scratch folder. Set `KONTHO_DRY` as well (its value stands in for the selected text) so that a test never presses keys or touches the clipboard while someone is using the computer. In such a run the windows stay hidden (`KONTHO_SHOW` shows them), and the `rehearse` command plays key presses through the real shortcut code. `KONTHO_LISTEN` turns on the real keyboard listener in such a run, and the log says whether keys arrive.

If something doesn't work, `%APPDATA%\app.kontho.desktop\kontho.log` (on a Mac `~/Library/Application Support/app.kontho.desktop/kontho.log`) says what started, stopped or failed. It never contains what was said or typed.

## Licence

[Apache 2.0](LICENSE). Work by others that Kontho builds on is listed in [NOTICE.md](NOTICE.md).
