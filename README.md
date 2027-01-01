<div align="center">

<img src="docs/icon.svg" width="112" alt="Kontho icon">

# Kontho (কণ্ঠ)

**Speak, and it's typed. In any app, on your own PC.**

Free voice dictation for Windows, running on Telegram's [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR).<br>
English and Bengali (বাংলা) work right after installing. More languages are one click away. Change language while you speak, and each sentence is written in its own.

### [Download for Windows](https://github.com/tanzim5/kontho/releases/latest)

Windows 10 or 11, 64-bit · no account · no server · open source

<br>

<img src="docs/wave.webp" width="720" alt="The voice bar: a thin line of dots rises with your voice in flowing colours while the words appear above it">

</div>

Hold **Ctrl + Win**, speak, let go. The words land where your cursor is. The line rises with your voice, and the words show up while you are still talking.

<br>

<div align="center">

## Make it yours

Two looks, **Wave** and **Glow**. The wave rises and falls in place, or travels to the left if you like that better. Any colour, or a soft gradient of two or three that flows as you speak.<br>
Pick one, mix your own, or press *Surprise me*.

<img src="docs/glow.webp" width="720" alt="Wave and Glow in one colour and in gradients">

<img src="docs/looks.png" width="820" alt="Settings: the look, colours, gradients and theme">

</div>

## What it does

| Function | What you get |
|---|---|
| **Dictation in any app** | Hold a key or go hands-free. Whispering works too. |
| **Clean text** | Takes out "um", rambling and repeats. Handles "scratch that", "new line", spoken lists and marks said by name. |
| **Your words** | A dictionary that learns names from your corrections, and snippets: say "my address" and the whole address is typed. |
| **The right tone** | Formal, casual, very casual or excited, chosen by the app you are in. |
| **Voice commands** | Select text, hold Ctrl+Alt+Win and say what to do with it. |
| **Your own rewrites** | Write an instruction, give it a shortcut, use it on selected text anywhere. |
| **Meeting notes** | Records both sides of a call, tells speakers apart, works with your calendar. Search every meeting, or ask a question about them. Already have a recording? Drop the video or sound file in, and Kontho writes down who said what. |
| **Clipboard history** | Everything you copied, searchable, with pins and groups. |
| **And also** | Scratchpad, history with search, your statistics, focus time, spoken file names in VS Code and Cursor. |

Rewriting, summaries and questions use the optional [AI writer](#the-ai-writer). It runs on your PC as well.

<div align="center">
<img src="docs/home.png" width="820" alt="The main window with things that were said">

<img src="docs/clipboard.png" width="405" alt="Clipboard history in the dark theme"> <img src="docs/insights.png" width="405" alt="Insights: words per day, and where you dictate">

<img src="docs/meeting.png" width="820" alt="A meeting: summary, and who said what">
</div>

## Private by design

Your voice, your words and your meetings stay on your computer. Recordings are thrown away once they are typed, unless you choose to keep them. Kontho only goes online for models you choose to download and calendar addresses you add yourself. The whole [privacy policy](PRIVACY.md) is one page.

## Install

1. Download the setup file from [Releases](https://github.com/tanzim5/kontho/releases/latest) and open it. It installs for your user only and asks for no administrator rights.
2. Kontho is new and not yet signed with a certificate, so your browser and Windows do not know it and may stop you. That is about it being unknown, not about something found in it. If you got the file from this page:
   - **Chrome** or **Edge** holds back the download: open the list of downloads (Ctrl+J) and choose to keep the file.
   - **"Windows protected your PC"**: choose **More info**, then **Run anyway**.
   - **Smart App Control blocked it**: this switch, found on some newer Windows 11 PCs, lets no unsigned app through and has no exception for a single app. Kontho cannot be installed there yet.

   To be sure that you have the real file, compare its SHA-256 sum with the one on the release page.
3. Kontho opens and asks which languages you speak and how it should look. Then try it right there.

<div align="center">
<img src="docs/welcome.png" width="720" alt="The welcome page: choosing languages">
</div>

You need 64-bit Windows 10 or 11 and about 200 MB of space. No graphics card is needed: Kontho uses what your processor offers, down to plain SSE2. The windows of the app use Microsoft's WebView2, which Windows 11 and most Windows 10 PCs already have; if it is missing, setup fetches it from Microsoft once.

### On a Mac

The Mac version is new: it passes its automatic tests, but few people have used it on a Mac of their own. It needs macOS 14.6 or later and Apple silicon. There is no download on the release page yet: build it (below), or, signed in to GitHub, take the disk image from the latest finished run of the [Mac workflow](https://github.com/tanzim5/kontho/actions/workflows/mac.yml).

Kontho is not signed with a paid Apple certificate, so the first time macOS refuses to open it. Go to System Settings, Privacy & Security, and choose **Open Anyway**. Kontho then shows which permissions it needs: Microphone and Accessibility. After an update macOS may ask for Accessibility again: remove Kontho from that list and add it anew. At your first meeting it asks to listen to the sound of the Mac, and if you want pictures of shared slides, to record the screen; macOS repeats that last question now and then.

## Use

| Keys | What happens |
|---|---|
| Hold Ctrl+Win | Dictate |
| Tap Ctrl+Win twice, or Ctrl+Win+Space | Hands-free; press again to finish |
| Esc | Cancel |
| Hold Ctrl+Alt+Win | Say what to do with the selected text |
| Alt+Shift+Z / Alt+Shift+X | Paste / copy the last transcript |
| Alt+Win+1 | Polish selected text |
| Alt+Win+2 | Turn selected text into a prompt for an AI; add your own in Settings, AI writer |
| Alt+Win+S | Scratchpad |
| Alt+Win+M | Start or stop meeting notes |
| Alt+Win+V | Clipboard history |

All of them can be changed in Settings. Drag the voice bar wherever you like, or right-click it to hide it for an hour. It stays out of sight while a film or a game fills the screen.

On a Mac they are:

| Keys | What happens |
|---|---|
| Hold Fn | Dictate |
| Tap Fn twice, or Fn+Space | Hands-free; press again to finish |
| Esc | Cancel |
| Hold Fn+Ctrl | Say what to do with the selected text |
| Ctrl+Cmd+V / Ctrl+Cmd+C | Paste / copy the last transcript |
| Ctrl+Option+1 | Polish selected text |
| Ctrl+Option+2 | Turn selected text into a prompt for an AI |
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

It adds meeting summaries, questions about your meetings, free-form rewriting of selected text, your own rewrites, and the best clean-up. Dictation, the clipboard and meeting transcripts work without it.

## How it works

- Kontho is written in Rust. The voice bar, which is always there, is a small native window that draws itself; it needs no browser, and its clock stops when nothing moves. Only the main window and the clipboard popup are web pages, and they exist only while you use them.
- After three minutes without dictation the speech models are put away too, and Kontho rests in about 15 MB of memory. They are back within a second when you speak.
- Speech recognition is [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR), linked into the app as native Rust. English and Bengali come in the installer; the other languages are optional downloads.
- Rambling is taken out by a 32 KB model of Kontho's own plus rules, in under a millisecond. English for now.
- The language model ("AI writer") is optional and runs inside Kontho, on the graphics card (Vulkan) if it has room and otherwise on the processor. The helper process that holds it closes after five idle minutes, which frees the memory.

Kontho goes online only for: models you choose to download (more speech languages 30 to 40 MB each, language model 1.3 or 2.7 GB, speaker model 29 MB; all checked against fixed SHA-256 sums) and calendar addresses you add yourself.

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

Kontho is an independent project. It is not made or endorsed by Telegram.

<br>

<div align="center">

<img src="docs/icon.svg" width="48" alt="">

**Kontho (কণ্ঠ)** is made by Tanzim.

Follow on X (Twitter): **[@tanzim31](https://x.com/tanzim31)**

</div>
