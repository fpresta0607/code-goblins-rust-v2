#!/usr/bin/env bash
set -euo pipefail
export GDK_BACKEND=x11
export WEBKIT_DISABLE_COMPOSITING_MODE=1
export LIBGL_ALWAYS_SOFTWARE=1
export LANG=C.UTF-8
openbox --sm-disable >"$GOBLINS_STATE_DIR/window-manager.log" 2>&1 &
wm=$!
pid=""
daemon=""
engine=""
session="native-qualification"
first="$(mktemp -d "${RUNNER_TEMP:-/tmp}/goblins-first-launch.XXXXXXXX")"
project="$(mktemp -d "${RUNNER_TEMP:-/tmp}/goblins-native-project.XXXXXXXX")"
request="$GOBLINS_STATE_DIR/native-resource-request.json"
policy="$GOBLINS_STATE_DIR/native-policy.json"
printf '%s\n' '{"memory_bytes":1048576,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"}' >"$request"
printf '%s\n' '{"host_memory_reserve_bytes":0,"host_memory_reserve_percent":0,"memory_budget_bytes":67108864,"cpu_slot_budget":1,"max_concurrent_jobs":1,"disk_floor_bytes":0,"max_snapshot_age_ms":5000}' >"$policy"
stop_herdr() {
  local state="$1" name="$2" endpoint socket
  endpoint="$(printf '%s\0%s' "$state" "$name" | sha256sum | cut -c1-32)"
  socket="/tmp/goblins-hc-$(id -u)/$endpoint.sock"
  if [ -S "$socket" ]; then
    HC_SOCKET="$socket" XDG_STATE_HOME="$state/herdr" timeout 15 "$GOBLINS_TEST_HERDR" server stop
    test ! -S "$socket"
  fi
}
stop_first_engine() {
  if [ -z "$engine" ] && [ -f "$first/connection.json" ]; then
    engine="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pid"])' "$first/connection.json" 2>/dev/null || true)"
    if [ -n "$engine" ] && ! grep -qF -- "$first" <<< "$(tr '\0' '\n' < "/proc/$engine/cmdline" 2>/dev/null || true)"; then engine=""; fi
  fi
  if [ -n "$engine" ]; then
    kill "$engine" 2>/dev/null || true
    for ((i=0;i<30;i++)); do
      if ! kill -0 "$engine" 2>/dev/null; then break; fi
      sleep 1
    done
    if kill -0 "$engine" 2>/dev/null; then
      kill -KILL "$engine" 2>/dev/null || true
      engine=""
      return 1
    fi
    engine=""
  fi
  stop_herdr "$first" goblins-v2
}
cleanup() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  if [ -n "$daemon" ]; then kill "$daemon" 2>/dev/null || true; wait "$daemon" 2>/dev/null || true; fi
  kill "$wm" 2>/dev/null || true
  wait "$wm" 2>/dev/null || true
  stop_first_engine || true
  stop_herdr "$GOBLINS_STATE_DIR" "$session"
}
trap cleanup EXIT
for ((i=0;i<30;i++)); do
  if grep -q _NET_ACTIVE_WINDOW <<< "$(xprop -root _NET_SUPPORTED 2>/dev/null || true)"; then break; fi
  kill -0 "$wm"
  sleep 1
done
grep -q _NET_ACTIVE_WINDOW <<< "$(xprop -root _NET_SUPPORTED)"
launch_shell() {
  env "$@" goblins-desktop >>"$GOBLINS_STATE_DIR/shell.log" 2>&1 &
  pid=$!
}
capture_window() {
  local pattern="$1" screenshot="$2" window="" colors=0
  for ((i=0;i<60;i++)); do
    kill -0 "$pid"
    window="$(xdotool search --onlyvisible --name "$pattern" 2>/dev/null | tail -1 || true)"
    if [ -n "$window" ]; then
      xdotool windowactivate --sync "$window"
      sleep 1
      import -window "$window" "$screenshot"
      colors="$(identify -format '%k' "$screenshot")"
      if [ "$colors" -gt 24 ]; then break; fi
    fi
    sleep 1
  done
  test -n "$window"
  test -s "$screenshot"
  test "$(identify -format '%k' "$screenshot")" -gt 24
  xwininfo -id "$window" | grep 'Map State: IsViewable'
}
close_shell() {
  xdotool key alt+F4
  for ((i=0;i<30;i++)); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 1
  done
  ! kill -0 "$pid" 2>/dev/null
  wait "$pid"
  pid=""
}
runtime="$GOBLINS_TEST_RUNTIME"
test -x "$runtime/goblinsd"
test -x "$runtime/herdr-core"
test -f "$runtime/web/index.html"
launch_shell GOBLINS_HC="$GOBLINS_STATE_DIR/no-herdr-core"
capture_window '^Code Goblins \| Herdr Core [0-9.]+ is not installed$' "$SCREENSHOT"
test ! -e "$GOBLINS_STATE_DIR/connection.json"
printf '%s\n' 'Visible offline native window and nonblank capture verified.'
close_shell
launch_shell GOBLINS_STATE_DIR="$first"
capture_window '^(Code Goblins|Goblins . Home)$' "${SCREENSHOT%.png}-first-launch.png"
started=0
for ((i=0;i<60;i++)); do
  kill -0 "$pid"
  if "$runtime/goblinsd" --state-dir "$first" resources >/dev/null 2>&1; then started=1; break; fi
  sleep 1
done
if [ "$started" != 1 ]; then cat "$first/desktop-engine.log" >&2 || true; fi
test "$started" = 1
engine="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pid"])' "$first/connection.json")"
tr '\0' '\n' < "/proc/$engine/cmdline" | grep -Fx -- "$runtime/herdr-core"
close_shell
engine=""
/usr/bin/python3 "$(dirname "$0")/native_tray_smoke.py" "$first" "$project"
stop_first_engine
printf '%s\n' 'First launch from the installed package started its own engine on the Herdr Core the package carries.'
# Start the actual installed controller and verify reconnect through the
# native client. No agent or provider account is used by this smoke.
"$runtime/goblinsd" --state-dir "$GOBLINS_STATE_DIR" serve --hc "$GOBLINS_TEST_HERDR" --hc-session "$session" --ui-dist "$runtime/web" --listen 127.0.0.1:0 --policy "$policy" >"$GOBLINS_STATE_DIR/controller.log" 2>&1 &
daemon=$!
ready=0
for ((i=0;i<60;i++)); do
  kill -0 "$daemon"
  if "$runtime/goblinsd" --state-dir "$GOBLINS_STATE_DIR" resources >/dev/null 2>&1; then ready=1; break; fi
  sleep 1
done
test "$ready" = 1
cli() { "$runtime/goblinsd" --state-dir "$GOBLINS_STATE_DIR" "$@"; }
session_state() {
  cli session status native-continuity | python3 -c 'import json,sys; x=json.load(sys.stdin); print(x.get("session",x)["launch_state"])'
}
session_address() {
  cli session status native-continuity | python3 -c 'import json,sys; x=json.load(sys.stdin); print(x.get("session",x)["address"])'
}
identity="$(sha256sum "$GOBLINS_STATE_DIR/connection.json" | cut -d' ' -f1)"
cli session start --id native-continuity --cwd "$project" --resources "$request" -- /bin/sh -c 'echo started >> launches; echo native-terminal-ready; while [ ! -f release ]; do sleep 0.1; done; echo native-terminal-finished'
ready=0
for ((i=0;i<60;i++)); do
  if [ "$(session_state)" = running ] && [ -s "$project/launches" ] && grep -q native-terminal-ready <<< "$(cli session read native-continuity)"; then ready=1; break; fi
  sleep 1
done
test "$ready" = 1
address="$(session_address)"
test -n "$address"
test "$address" != None
assert_continuity() {
  kill -0 "$daemon"
  test "$identity" = "$(sha256sum "$GOBLINS_STATE_DIR/connection.json" | cut -d' ' -f1)"
  test "$(session_state)" = running
  test "$(session_address)" = "$address"
  test "$(cat "$project/launches")" = started
  grep -q native-terminal-ready <<< "$(cli session read native-continuity)"
}
launch_shell
capture_window '^(Code Goblins|Goblins . Home)$' "${SCREENSHOT%.png}-connected.png"
assert_continuity
close_shell
assert_continuity
launch_shell
capture_window '^(Code Goblins|Goblins . Home)$' "${SCREENSHOT%.png}-reconnected.png"
assert_continuity
close_shell
assert_continuity
touch "$project/release"
finished=0
for ((i=0;i<60;i++)); do
  if [ "$(session_state)" = finished ] && grep -q native-terminal-finished <<< "$(cli session read native-continuity)"; then finished=1; break; fi
  sleep 1
done
test "$finished" = 1
test "$(cat "$project/launches")" = started
printf '%s\n' 'Installed Home closed and reopened twice while the same real Herdr terminal continued; one launch, retained output and unchanged controller identity verified.'
