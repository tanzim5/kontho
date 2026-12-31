#!/bin/sh
# Tries the finished app on a Mac that nobody uses (a GitHub runner): real key presses, real pasting, real windows.
# It gives Kontho every permission by itself, so never run it on a Mac that belongs to a person.
[ -n "$GITHUB_ACTIONS" ] || { echo "Only for a runner."; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd); out=${1:-$root/try}; mkdir -p "$out/data"; out=$(cd "$out" && pwd)
app="$root/src-tauri/target/release/bundle/macos/Kontho.app"; id=app.kontho.desktop
sw_vers; csrutil status
allow() { # which database, which permission, for whom, bundle id (0) or path (1)
  $1 "INSERT OR REPLACE INTO access(service,client,client_type,auth_value,auth_reason,auth_version,indirect_object_identifier,flags) VALUES('$2','$3',$4,2,3,1,'UNUSED',0);" || echo "not allowed: $2 $3"; }
sysdb() { sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" "$1"; }
userdb() { sqlite3 "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "$1"; }
cp -R "$app" /Applications/; app=/Applications/Kontho.app
for s in Accessibility ListenEvent PostEvent ScreenCapture; do allow sysdb kTCCService$s $id 0; done
for s in Microphone AudioCapture; do allow userdb kTCCService$s $id 0; done
swiftc -O -o "$out/keys" "$root/scripts/try-mac-keys.swift" || exit 1
for s in Accessibility PostEvent ScreenCapture; do allow sysdb kTCCService$s "$out/keys" 1; done
sudo killall tccd 2>/dev/null; killall tccd 2>/dev/null; sleep 1
defaults write com.apple.HIToolbox AppleFnUsageType -int 0
shot() { screencapture -x "$out/$1.png" || echo "no picture: $1"; }
log() { echo "--- kontho.log"; cat "$out/data/kontho.log"; }
fail=0; check() { if printf '%s' "$2" | grep -qi "$3"; then echo "ok: $1"; else echo "WRONG: $1: $2"; fail=1; fi; }

say -v Samantha -o "$out/say.wav" --data-format=LEI16@16000 "Hello from the Mac. This is a test of the voice."
printf '' > "$out/note.txt"
open -a TextEdit "$out/note.txt"; sleep 4
open --env KONTHO_DATA="$out/data" --env KONTHO_FAKE_MIC="$out/say.wav" "$app" --args --hidden
sleep 14; log
open -a TextEdit; sleep 1; shot rest
"$out/keys" hold 63 5 & sleep 2.5; shot speaking; wait; sleep 4; shot done
text=$("$out/keys" read TextEdit); check "dictation is pasted" "$text" "test of the voice"
printf 'copied elsewhere' | pbcopy; sleep 2
"$out/keys" press ctrl,alt 9; sleep 3; shot clipboard; "$out/keys" press none 36; sleep 2
text=$("$out/keys" read TextEdit); check "the clipboard window pastes" "$text" "copied elsewhere"
check "the clipboard is as it was" "$(pbpaste)" "copied elsewhere"
open "$app"; sleep 4; shot window
log; ps -axo rss,%cpu,comm | grep -i "kontho" | grep -v grep
sleep 5; top -l 2 -s 5 -pid "$(pgrep -x kontho)" -stats pid,cpu,mem,idlew | tail -1
ls "$HOME/Library/Logs/DiagnosticReports" 2>/dev/null | grep -i kontho && cp "$HOME"/Library/Logs/DiagnosticReports/*ontho* "$out"/
exit $fail
