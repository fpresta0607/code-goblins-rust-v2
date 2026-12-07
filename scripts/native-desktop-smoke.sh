#!/usr/bin/env bash
set -euo pipefail
export WEBKIT_DISABLE_COMPOSITING_MODE=1
export LIBGL_ALWAYS_SOFTWARE=1
openbox --sm-disable >"$GOBLINS_STATE_DIR/window-manager.log" 2>&1 &
wm=$!
goblins-desktop >"$GOBLINS_STATE_DIR/shell.log" 2>&1 &
pid=$!
cleanup() {
  kill "$pid" "$wm" 2>/dev/null || true
  wait "$pid" "$wm" 2>/dev/null || true
}
trap cleanup EXIT
window=""
for ((i=0;i<60;i++)); do
  kill -0 "$pid"
  window="$(xdotool search --onlyvisible --name '^Code Goblins.*Disconnected|^Code Goblins.*disconnected' 2>/dev/null | tail -1 || true)"
  if [ -n "$window" ]; then
    xdotool windowactivate --sync "$window"
    sleep 1
    import -window "$window" "$SCREENSHOT"
    colors="$(identify -format '%k' "$SCREENSHOT")"
    # A valid capture must contain rendered artwork/text, not a black screen.
    if [ "$colors" -gt 24 ]; then break; fi
  fi
  sleep 1
done
test -n "$window"
test -s "$SCREENSHOT"
test "$(identify -format '%k' "$SCREENSHOT")" -gt 24
test ! -e "$GOBLINS_STATE_DIR/connection.json"
xwininfo -id "$window" | grep 'Map State: IsViewable'
printf '%s\n' 'Visible offline native window and nonblank capture verified.'
