#!/usr/bin/env bash
set -euo pipefail
export WEBKIT_DISABLE_COMPOSITING_MODE=1
export LIBGL_ALWAYS_SOFTWARE=1
openbox --sm-disable >"$GOBLINS_STATE_DIR/window-manager.log" 2>&1 &
wm=$!
pid=""
daemon=""
session="native-qualification"
cleanup() {
  if [ -n "$pid" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  if [ -n "$daemon" ]; then kill "$daemon" 2>/dev/null || true; wait "$daemon" 2>/dev/null || true; fi
  endpoint="$(printf '%s\0%s' "$GOBLINS_STATE_DIR" "$session" | sha256sum | cut -c1-32)"
  socket="/tmp/goblins-hc-$(id -u)/$endpoint.sock"
  if [ -S "$socket" ]; then
    HC_SOCKET="$socket" XDG_STATE_HOME="$GOBLINS_STATE_DIR/herdr" timeout 15 "$GOBLINS_TEST_HERDR" --session "$session" server stop || true
  fi
  kill "$wm" 2>/dev/null || true
  wait "$wm" 2>/dev/null || true
}
trap cleanup EXIT
launch_shell() {
  goblins-desktop >>"$GOBLINS_STATE_DIR/shell.log" 2>&1 &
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
launch_shell
capture_window '^Code Goblins.*[Dd]isconnected' "$SCREENSHOT"
test ! -e "$GOBLINS_STATE_DIR/connection.json"
printf '%s\n' 'Visible offline native window and nonblank capture verified.'
close_shell
# Start the actual installed controller and verify reconnect through the
# native client. No agent or provider account is used by this smoke.
runtime="$GOBLINS_TEST_RUNTIME"
test -x "$runtime/goblinsd"
test -f "$runtime/web/index.html"
"$runtime/goblinsd" --state-dir "$GOBLINS_STATE_DIR" serve --hc "$GOBLINS_TEST_HERDR" --hc-session "$session" --ui-dist "$runtime/web" --listen 127.0.0.1:0 >"$GOBLINS_STATE_DIR/controller.log" 2>&1 &
daemon=$!
ready=0
for ((i=0;i<60;i++)); do
  kill -0 "$daemon"
  if "$runtime/goblinsd" --state-dir "$GOBLINS_STATE_DIR" resources >/dev/null 2>&1; then ready=1; break; fi
  sleep 1
done
test "$ready" = 1
identity="$(sha256sum "$GOBLINS_STATE_DIR/connection.json" | cut -d' ' -f1)"
launch_shell
capture_window '^Code Goblins$' "${SCREENSHOT%.png}-connected.png"
close_shell
kill -0 "$daemon"
test "$identity" = "$(sha256sum "$GOBLINS_STATE_DIR/connection.json" | cut -d' ' -f1)"
"$runtime/goblinsd" --state-dir "$GOBLINS_STATE_DIR" resources >/dev/null
printf '%s\n' 'Installed Home reconnect and client-only close verified against one controller instance.'
