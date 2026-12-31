#!/bin/sh
# Tries the finished app on a Mac that nobody uses (a GitHub runner): real key presses, real pasting, real windows, real sound.
# It gives Kontho every permission by itself, so never run it on a Mac that belongs to a person.
#   try-mac.sh <Kontho.app> keys|sound|writer <folder for what it finds>
[ -n "$GITHUB_ACTIONS" ] || { echo "Only for a runner."; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd); part=$2; mkdir -p "$3/data"; out=$(cd "$3" && pwd); id=app.kontho.desktop
cp -R "$1" /Applications/; app=/Applications/Kontho.app; db="$out/data/kontho.db"
fail=0; codesign --verify --deep --strict "$app" && echo "ok: the signature holds" || fail=1
check() { if printf '%s' "$2" | grep -qiE "$3"; then echo "ok: $1"; else echo "WRONG: $1: $2"; fail=1; fi; }
log() { echo "--- kontho.log"; cat "$out/data/kontho.log"; echo "---"; }
finish() { log; ls "$HOME/Library/Logs/DiagnosticReports" 2>/dev/null | grep -i kontho && { fail=1; cp "$HOME"/Library/Logs/DiagnosticReports/*ontho* "$out"/; }; rm -rf "$out/data/models"; exit $fail; }

if [ "$part" = writer ]; then
  # The light model is not very large, and shows whether the engine works on the processor and on Metal.
  curl -sSL -o "$RUNNER_TEMP/m.gguf" "$(sed -n 's/.*url: "\(.*2B-Q4_K_M.gguf\)".*/\1/p' "$root/src-tauri/src/llm.rs")"; ls -l "$RUNNER_TEMP/m.gguf"
  for mode in 1 2 0; do
    echo "--- mode $mode"
    say='{"system":"Reply with the tidied text only.","shots":[["um hello there","Hello there."]],"user":"so um we could uh meet on friday at ten","max":40,"temp":0.0}'
    r=$( (printf '%s\n%s\n' "$say" "$say") | /usr/bin/time -p "$app/Contents/MacOS/kontho" --llm-worker "$RUNNER_TEMP/m.gguf" $mode 2>"$out/writer$mode.txt"); echo "$r" | head -40; tail -5 "$out/writer$mode.txt"
    check "the AI writer answers in mode $mode" "$(printf '%s' "$r" | tr -d '\n')" 'friday.*done'
  done
  exit $fail
fi

allow() { # which database, which permission, for whom, bundle id (0) or path (1)
  $1 "INSERT OR REPLACE INTO access(service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags) VALUES('$2','$3',$4,2,3,1,'UNUSED',0);" || echo "not allowed: $2 $3"; }
sysdb() { sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "$1"; }
userdb() { sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "$1"; }
sw_vers; csrutil status
for s in Accessibility ListenEvent PostEvent ScreenCapture; do allow sysdb kTCCService$s $id 0; done
for s in Microphone AudioCapture; do allow userdb kTCCService$s $id 0; done
swiftc -O -o "$out/keys" "$root/scripts/try-mac-keys.swift" || exit 1
for s in Accessibility PostEvent ScreenCapture; do allow sysdb kTCCService$s "$out/keys" 1; done
sudo killall tccd 2>/dev/null; killall tccd 2>/dev/null; sleep 1
defaults write com.apple.HIToolbox AppleFnUsageType -int 0
shot() { screencapture -x "$out/$1.png" || echo "no picture: $1"; }
printf '' > "$out/note.txt"; open -a TextEdit "$out/note.txt"; sleep 3
words="Hello from the Mac. This is a test of the voice."
settings() { sqlite3 "$db" "CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1), json TEXT NOT NULL); INSERT OR REPLACE INTO settings VALUES(1,'$1');"; }

if [ "$part" = keys ]; then
  say -v Samantha -o "$out/say.wav" --data-format=LEI16@16000 "$words"
  open --env KONTHO_DATA="$out/data" --env KONTHO_FAKE_MIC="$out/say.wav" "$app" --args --hidden; sleep 12; log
  open -a TextEdit; sleep 1; shot rest
  "$out/keys" hold 63 5 & sleep 2.5; shot speaking; wait; sleep 4; shot done
  check "dictation is pasted" "$("$out/keys" read TextEdit)" "test of the voice"
  "$out/keys" hold 63 4; sleep 4
  check "a second one continues the text" "$("$out/keys" read TextEdit)" "voice.*hello"
  "$out/keys" press fn 49; sleep 4; shot handsfree; "$out/keys" press fn 49; sleep 4
  check "Fn and Space start and end hands-free" "$(tail -3 "$out/data/kontho.log" | tr '\n' ' ')" "handsFree.*[1-9][0-9]* words"
  ("$out/keys" hold2 63 59 2 &); sleep 1.2; shot command; sleep 3
  check "Fn and Ctrl start command mode" "$(tail -4 "$out/data/kontho.log")" "now command"
  printf 'copied elsewhere' | pbcopy; sleep 2
  "$out/keys" press ctrl,alt 9; sleep 3; shot clipboard; "$out/keys" press none 36; sleep 2
  check "the clipboard window pastes" "$("$out/keys" read TextEdit)" "copied elsewhere"
  check "the clipboard is as it was" "$(pbpaste)" "copied elsewhere"
  load() { top -l 2 -s 5 -pid "$(pgrep -x kontho)" -stats pid,cpu,mem,idlew,power | tail -2; }
  sleep 4; echo "at rest:"; load
  open "$app"; sleep 4; shot window
  check "the window has the keyboard" "$("$out/keys" front)" "kontho"
  check "the menus are its own" "$("$out/keys" menu)" "kontho"
  "$out/keys" press cmd 13; sleep 2; check "Cmd+W closes it" "$("$out/keys" front)" "^(textedit|finder)$"
  echo "after the window:"; load
  place() { sqlite3 "$db" "SELECT json_extract(json,'$.barPlace') FROM settings"; }
  "$out/keys" click 512 693; sleep 1; shot menu; "$out/keys" press none 126; "$out/keys" press none 36; sleep 3
  check "the menu of the voice bar opens the window" "$("$out/keys" front)" "kontho"; "$out/keys" press cmd 13; sleep 2
  "$out/keys" drag 512 693 90 420; sleep 2; shot left; check "the voice bar can be dragged to the left" "$(place)" "left"
  "$out/keys" hold 63 4; sleep 4; check "and still hears" "$(tail -1 "$out/data/kontho.log")" "[1-9][0-9]* words"
  "$out/keys" click 44 383; sleep 1; "$out/keys" press none 125; "$out/keys" press none 125; "$out/keys" press none 36; sleep 1; shot hiding; sleep 5; shot hidden
fi

if [ "$part" = sound ]; then
  # A pretend sound card whose loudspeaker is its microphone, so that the real recording code has something to hear.
  brew install --quiet --cask blackhole-2ch 2>&1 | tail -2; sudo killall coreaudiod; sleep 4
  system_profiler SPAudioDataType | grep -E "^ +[A-Z].*:$|Default"
  settings '{"rev":5,"onboarded":true,"mic":"BlackHole 2ch","barColor":"#00c6ff,#7a5cff","muteAudio":false,"sounds":false,"callPrompt":false,"slides":true,"clipImages":true}'
  open --env KONTHO_DATA="$out/data" "$app" --args --hidden; sleep 12; log
  open -a TextEdit; sleep 1
  ("$out/keys" hold 63 8 &) ; sleep 1.5; say -a "BlackHole 2ch" -v Samantha "$words"; sleep 9; shot microphone
  check "the real microphone is heard" "$("$out/keys" read TextEdit)" "test of the voice"
  "$out/keys" press cmd 0; ("$out/keys" hold2 63 59 6 &); sleep 1.5; say -a "BlackHole 2ch" -v Samantha "Make this upper case."; sleep 7
  check "command mode changes the selected text" "$("$out/keys" read TextEdit | grep -c 'TEST OF THE VOICE')" "^1$"
  if say -v '?' | grep -q bn_IN; then
    ("$out/keys" hold 63 8 &); sleep 1.5; say -a "BlackHole 2ch" -v "$(say -v '?' | grep bn_IN | head -1 | sed 's/ *bn_IN.*//')" "আমি কাল সকালে অফিসে যাব"; sleep 8; echo "Bengali: $("$out/keys" read TextEdit)"
  else echo "This Mac has no Bengali voice to try."; fi
  "$out/keys" press ctrl,alt 46; sleep 4; say -a "BlackHole 2ch" -v Samantha "The meeting starts now. We talk about the plan for next week."; sleep 3; shot meeting; sleep 2
  "$out/keys" press ctrl,alt 46; sleep 6
  sqlite3 "$db" "SELECT speaker, text FROM segments"
  check "a meeting hears the others" "$(sqlite3 "$db" "SELECT text FROM segments WHERE speaker='Others'" | tr '\n' ' ')" "plan"
  check "a meeting hears you" "$(sqlite3 "$db" "SELECT text FROM segments WHERE speaker='You'" | tr '\n' ' ')" "plan"
  find "$out/data" -name '*.jpg' | xargs ls -l; check "a picture of the screen is kept when asked for" "$(find "$out/data" -name '*.jpg' | head -1)" jpg
  pkill -x kontho; sleep 1; settings '{"rev":5,"onboarded":true,"callPrompt":false,"barLook":"glow","barColor":"#ff5f8f,#a05bff,#3fa9ff","mic":"BlackHole 2ch"}'
  open --env KONTHO_DATA="$out/data" "$app" --args --hidden; sleep 10; open -a TextEdit; sleep 1
  muted() { osascript -e 'output muted of (get volume settings)'; }
  before=$(muted); ("$out/keys" hold 63 4 &) ; sleep 2.5; during=$(muted); shot glow; sleep 5
  check "other sound is muted while you speak, and comes back" "$before $during $(muted)" "false true false"
fi
finish
