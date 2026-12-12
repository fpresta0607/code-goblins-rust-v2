#!/usr/bin/env bash
set -euo pipefail
package="${1:?usage: native-desktop-smoke-macos.sh <dmg>}"
picture="${SCREENSHOT:?SCREENSHOT must name the picture to save}"
root="$(cd "${RUNNER_TEMP:?RUNNER_TEMP must name a temporary folder}" && pwd -P)"
here="$(cd "$(dirname "$0")" && pwd -P)"
mount="$root/goblins-macos-dmg"
app="$root/goblins-macos-app/Code Goblins.app"
state="$root/goblins-macos-state"
shell_log="$root/goblins-macos-shell.log"
helper="$root/macos-window"
pid=""
attached=""
seen=""

say() { printf '%s\n' "$*"; }
fail() {
  printf 'FAILED: %s\n' "$*" >&2
  exit 1
}
bounded() {
  local seconds="$1"
  shift
  perl -e 'alarm shift @ARGV; exec { $ARGV[0] } @ARGV or die "cannot run $ARGV[0]: $!\n"' "$seconds" "$@" </dev/null
}
process_state() {
  ps -o pid=,stat=,etime=,comm= -p "$pid" || say "process $pid is gone"
}
cleanup() {
  local status="$?"
  set +e
  if [ "$status" -ne 0 ] && screencapture -x "$root/goblins-macos-failure-screen.png"; then
    say "The whole screen at the failure is saved as goblins-macos-failure-screen.png."
  fi
  if [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; then
    say "Process state before it is killed: $(process_state)"
    kill -KILL "$pid"
  fi
  if [ -f "$shell_log" ]; then
    say "Last lines the app wrote to its output:"
    tail -n 60 "$shell_log" | sed 's/^/  app: /'
  fi
  if [ -n "$attached" ]; then hdiutil detach -force "$mount" >/dev/null; fi
  exit "$status"
}
trap cleanup EXIT

note_titles() {
  local source="$1" name
  while IFS= read -r name; do
    if [ -z "$name" ]; then continue; fi
    case "$seen" in
      *"[$name]"*) ;;
      *)
        seen="$seen [$name]"
        say "Window title seen through $source: $name"
        ;;
    esac
    if grep -Eq -- "$wanted" <<<"$name"; then matched="$name"; fi
  done <<<"$2"
}

system_events_titles() {
  bounded 10 osascript \
    -e 'on run argv' \
    -e 'tell application "System Events" to set titles to name of every window of (first process whose unix id is (item 1 of argv as integer))' \
    -e "set AppleScript's text item delimiters to linefeed" \
    -e 'return titles as text' \
    -e 'end run' "$pid" 2>&1
}

menu_bar_titles() {
  bounded 10 osascript \
    -e 'on run argv' \
    -e 'tell application "System Events" to set found to name of every menu bar item of menu bar 1 of (first process whose unix id is (item 1 of argv as integer))' \
    -e "set AppleScript's text item delimiters to linefeed" \
    -e 'return found as text' \
    -e 'end run' "$pid" 2>&1
}

menu_item_titles() {
  bounded 10 osascript \
    -e 'on run argv' \
    -e 'tell application "System Events" to set found to name of every menu item of menu 1 of menu bar item (item 2 of argv) of menu bar 1 of (first process whose unix id is (item 1 of argv as integer))' \
    -e "set AppleScript's text item delimiters to linefeed" \
    -e 'return found as text' \
    -e 'end run' "$pid" "$1" 2>&1
}

choose_lifecycle_action() {
  bounded 15 osascript \
    -e 'on run argv' \
    -e 'set actionName to item 2 of argv' \
    -e 'tell application "System Events"' \
    -e 'tell (first process whose unix id is (item 1 of argv as integer))' \
    -e 'set frontmost to true' \
    -e 'tell menu 1 of menu bar item 2 of menu bar 1' \
    -e 'if not (enabled of menu item actionName) then error "Disabled: " & actionName' \
    -e 'click menu item actionName' \
    -e 'end tell' \
    -e 'end tell' \
    -e 'end tell' \
    -e 'end run' "$pid" "$1"
}

check_edit_menu() {
  local titles items wanted
  if ! titles="$(menu_bar_titles)"; then
    fail "System Events did not list the app's menu bar ($titles), so the Edit menu cannot be checked; the macos-15 runner lets System Events read it, so this is a failure and never a skip"
  fi
  say "The menu bar holds: $(tr '\n' '|' <<<"$titles")"
  if ! grep -qx 'Edit' <<<"$titles"; then fail "the menu bar has no Edit menu, so Cmd X, C, V, A and Z do nothing in the page"; fi
  if ! items="$(menu_item_titles Edit)"; then fail "System Events listed the menu bar but not the items of its Edit menu: $items"; fi
  for wanted in Undo Redo Cut Copy Paste 'Select All'; do
    if ! grep -qx -- "$wanted" <<<"$items"; then fail "the Edit menu has no $wanted item; it holds: $(tr '\n' '|' <<<"$items")"; fi
  done
  say "The Edit menu holds Undo, Redo, Cut, Copy, Paste and Select All."
}

picture_size_and_colours() {
  sips -s format bmp "$1" --out "$root/goblins-macos-window.bmp" >/dev/null
  python3 - "$root/goblins-macos-window.bmp" <<'PYTHON'
import sys

data = open(sys.argv[1], "rb").read()
offset = int.from_bytes(data[10:14], "little")
width = int.from_bytes(data[18:22], "little", signed=True)
height = abs(int.from_bytes(data[22:26], "little", signed=True))
depth = int.from_bytes(data[28:30], "little") // 8
stride = (width * depth + 3) // 4 * 4
rows = [data[offset + row * stride:offset + row * stride + width * depth] for row in range(height)]
colours = {row[index:index + depth] for row in rows for index in range(0, len(row), depth)}
print(f"{width}x{height} {len(colours)}")
PYTHON
}

capture_window() {
  local wanted="$1" saved="$2" deadline="$((SECONDS + 120))" matched="" output="" status=0 number="" name="" titles=""
  local refused="" unnamed="" measured="" colours=0 last="no picture"
  while [ -z "$matched" ]; do
    if ! kill -0 "$pid" 2>/dev/null; then
      if wait "$pid"; then status=0; else status="$?"; fi
      pid=""
      fail "the app exited with status $status before a window titled like $wanted appeared; titles seen:${seen:- none}"
    fi
    if output="$("$helper" "$pid")"; then status=0; else status="$?"; fi
    case "$status" in
      0)
        { IFS= read -r number; IFS= read -r name; } <<<"$output"
        note_titles "the window list" "$name"
        ;;
      1) ;;
      3)
        number="$output"
        if [ -z "$unnamed" ]; then
          unnamed=yes
          say "The window list gives window $number no name, as it does for a process without screen recording permission, so titles are read through System Events."
        fi
        if titles="$(system_events_titles)"; then
          note_titles "System Events" "$titles"
        else
          status="$?"
          if [ "exit $status: $titles" != "$refused" ]; then
            refused="exit $status: $titles"
            say "System Events answered $refused"
          fi
        fi
        ;;
      *) fail "the window helper exited with status $status: $output" ;;
    esac
    if [ -z "$matched" ] && [ "$SECONDS" -ge "$deadline" ]; then
      fail "no window of pid $pid was titled like $wanted within 120 seconds; titles seen:${seen:- none}; last System Events answer: ${refused:-none}; process: $(process_state)"
    fi
    if [ -z "$matched" ]; then sleep 0.5; fi
  done
  say "Window $number is titled \"$matched\", which matches $wanted."
  deadline="$((SECONDS + 30))"
  while :; do
    if screencapture -x -o -l"$number" "$saved" && [ -s "$saved" ]; then
      measured="$(picture_size_and_colours "$saved")"
      colours="${measured##* }"
      last="${measured% *} pixels with $colours distinct colours"
      say "Captured window $number as $last."
      if [ "$colours" -gt 24 ]; then break; fi
    else
      say "screencapture saved no picture of window $number."
    fi
    if [ "$SECONDS" -ge "$deadline" ]; then
      fail "within 30 seconds no picture of window $number had more than 24 distinct colours, the Linux check's bar for a page that is not one flat colour; last: $last"
    fi
    sleep 1
  done
}

say "macOS $(sw_vers -productVersion) on $(uname -m), dmg $(basename "$package")"
mkdir -p "$mount" "$(dirname "$app")"
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$package" >/dev/null
attached=1
if [ ! -d "$mount/Code Goblins.app" ]; then fail "the dmg holds no Code Goblins.app; it holds: $(ls -A "$mount" | tr '\n' ' ')"; fi
ditto "$mount/Code Goblins.app" "$app"
say "Copied Code Goblins.app out of the dmg to $app."

quarantined="$(find "$app" -xattrname com.apple.quarantine | wc -l | tr -d ' ')"
if [ "$quarantined" -gt 0 ]; then find "$app" -xattrname com.apple.quarantine -exec xattr -d com.apple.quarantine {} +; fi
left="$(find "$app" -xattrname com.apple.quarantine | wc -l | tr -d ' ')"
say "Quarantine: $quarantined files carried com.apple.quarantine after the copy and $left carry it now."
if [ "$left" -ne 0 ]; then fail "the quarantine mark could not be removed from $left files"; fi

if signature="$(codesign -dv --verbose=4 "$app" 2>&1)"; then status=0; else status="$?"; fi
say "codesign -dv exited $status and printed:"
printf '%s\n' "$signature" | sed 's/^/  codesign: /'
case "$signature" in
  *"not signed at all"*) say "Signature: none, the app is unsigned." ;;
  *"Signature=adhoc"*) say "Signature: ad hoc, with no signing identity." ;;
  *"Authority=Developer ID Application"*) say "Signature: Developer ID." ;;
  *) say "Signature: another kind, see the codesign lines above." ;;
esac
if assessment="$(spctl --assess --type execute -vv "$app" 2>&1)"; then status=0; else status="$?"; fi
say "spctl --assess exited $status and printed:"
printf '%s\n' "$assessment" | sed 's/^/  spctl: /'
if [ "$status" -eq 0 ]; then say "Gatekeeper: accepted."; else say "Gatekeeper: not accepted, as expected for a build without a Developer ID and notarisation."; fi
if ! usage="$(plutil -extract NSMicrophoneUsageDescription raw -o - "$app/Contents/Info.plist" 2>&1)" || [ -z "$usage" ]; then
  fail "the app's Info.plist carries no NSMicrophoneUsageDescription, so macOS would refuse dictation the microphone: $usage"
fi
say "Info.plist asks for the microphone with: $usage"

home="$(cd "$HOME" && pwd -P)"
if [ -n "${GOBLINS_HC+set}" ]; then say "GOBLINS_HC is set here; the app is started without it."; else say "GOBLINS_HC is not set."; fi
for candidate in "$home/.local/bin/hc" "$home/.cargo/bin/hc" /opt/homebrew/bin/hc /usr/local/bin/hc /usr/bin/hc; do
  if [ -f "$candidate" ] && [ -x "$candidate" ]; then
    fail "an executable hc is at $candidate, where herdr() in apps/desktop/src-tauri/src/engine_unix.rs looks, so the shell would start the engine instead of saying Herdr is missing"
  fi
  say "No executable hc at $candidate, one of the paths herdr() in apps/desktop/src-tauri/src/engine_unix.rs searches."
done

mkdir -m 700 "$state"
state="$(cd "$state" && pwd -P)"
version="$(swiftc --version 2>&1)"
say "Compiling the window helper with $(head -n 1 <<<"$version")"
swiftc -o "$helper" "$here/macos-window.swift"

env -u GOBLINS_HC GOBLINS_STATE_DIR="$state" "$app/Contents/MacOS/goblins-desktop" >"$shell_log" 2>&1 &
pid="$!"
say "Started the app as pid $pid with the state folder $state."
capture_window '^Code Goblins \| Herdr Core [0-9.]+ is not installed$' "$picture"
check_edit_menu
choose_lifecycle_action 'Stop engine'
capture_window '^Code Goblins \| The engine is stopped$' "$root/goblins-native-offline-stopped.png"
choose_lifecycle_action 'Restart controller'
capture_window '^Code Goblins \| Herdr Core [0-9.]+ is not installed$' "$root/goblins-native-offline-restart.png"
choose_lifecycle_action 'Restart UI'
say 'Stop engine showed the stopped page and Restart controller reached missing Herdr again. Restart UI was invoked offline. Live reload, drafts, process identity and busy work require Herdr and run on Linux.'

kill -TERM "$pid"
deadline="$((SECONDS + 30))"
while kill -0 "$pid" 2>/dev/null; do
  if [ "$SECONDS" -ge "$deadline" ]; then fail "the app was still running 30 seconds after TERM: $(process_state)"; fi
  sleep 0.2
done
if wait "$pid"; then status=0; else status="$?"; fi
pid=""
say "The app exited after TERM with status $status; 143 is an exit by the signal itself."
held="$(find "$state" -mindepth 1 -maxdepth 1 -exec basename {} \; | tr '\n' ' ')"
say "The state folder holds: ${held:-nothing}"
if [ -e "$state/connection.json" ] || [ -L "$state/connection.json" ]; then fail "the app wrote $state/connection.json although Herdr is missing"; fi
say 'Proved on this runner: the app started from the dmg without Herdr showed the title for missing Herdr, a picture of its window is not one flat colour, and it ended on TERM without writing connection.json.'
