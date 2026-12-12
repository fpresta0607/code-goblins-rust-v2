# Runs inside the WSL distribution. The Windows shell sends this text to
# /bin/sh on standard input, after one quoted assignment for each variable:
# ACTION, ROOT_REL, STATE_REL and HERDR_VERSION always, RESOURCES, COMMIT and
# ARCHIVE for install, RESOURCES, HERDR_ARCHIVE and HERDR_SHA256 for herdr, NONCE and OPENING for open.
# It answers with one key=value line per fact after a marker line. It reads
# the address and process id from the controller's connection record and
# never prints the instance token kept in the same file, only its signature of NONCE, the code and OPENING.

fail() {
  printf 'error=%s\n' "$(printf '%s' "$1" | tr '\n' ' ')"
  exit 1
}

installer() {
  python3 "$root/installer/install-development.py" --root "$root" "$@" </dev/null
}

# A tool found only on a mounted Windows drive is a Windows program.
probe() {
  for name in git python3 bwrap node npx openssl Xvfb pasta; do
    found=$(command -v "$name" 2>/dev/null) || found=
    case "$found" in
      '' | /mnt/*) echo "tool.$name=missing" ;;
      *) echo "tool.$name=present" ;;
    esac
  done
  if [ -f "$root/selection.json" ]; then
    printf 'selection=%s\n' "$(head -c 4096 "$root/selection.json" | tr -d '\n')"
  else
    echo "selection=none"
  fi
  if [ -d "$pending" ]; then
    printf 'pending=%s\n' "$(head -c 64 "$pending/candidate")"
  fi
  if [ -f "$root/returned-engine" ]; then
    printf 'returned=%s\n' "$(head -c 64 "$root/returned-engine")"
  fi
  if [ -x "$herdr" ]; then echo "herdr=present"; else echo "herdr=missing"; fi
}

# Sets engine to stopped, unverifiable or found, and for found also address,
# pid, binary and owner. A record whose process is gone is a stopped engine.
locate() {
  record="$state/connection.json"
  engine=stopped
  if [ ! -e "$record" ] && [ ! -L "$record" ]; then return; fi
  engine=unverifiable
  if [ -L "$record" ] || [ ! -f "$record" ] || [ ! -O "$record" ]; then return; fi
  case "$(stat -c %a "$record")" in
    ?00) ;;
    *) return ;;
  esac
  fields=$(python3 -c 'import json, sys
value = json.load(open(sys.argv[1], "rb"))
print(value["address"], int(value["pid"]))' "$record" 2>/dev/null </dev/null) || return
  address=${fields% *}
  pid=${fields#* }
  binary=$(readlink "/proc/$pid/exe" 2>/dev/null) || binary=
  case "$binary" in
    "$root"/versions/*/bin/goblinsd) owner=desktop ;;
    */goblinsd) owner=other ;;
    *)
      engine=stopped
      return
      ;;
  esac
  engine=found
}

# The engine's own client authenticates with the record, inside this
# distribution. Only the two job counts leave it.
status() {
  locate
  if [ "$engine" != found ]; then
    echo "engine=$engine"
    return
  fi
  echo "owner=$owner"
  echo "address=$address"
  if overview=$(timeout 10 "$binary" --state-dir "$state" resources 2>/dev/null </dev/null) &&
    counts=$(printf '%s' "$overview" | python3 -c 'import json, sys
value = json.load(sys.stdin)
print(int(value["active_jobs"]), int(value["queued_jobs"]))' 2>/dev/null); then
    echo "engine=running"
    echo "active_jobs=${counts% *}"
    echo "queued_jobs=${counts#* }"
  else
    echo "engine=unanswered"
  fi
}

open_home() {
  locate
  [ "$engine" = found ] || fail "the engine is not running"
  home=$(timeout 10 "$binary" --state-dir "$state" open --print 2>/dev/null </dev/null) ||
    fail "the engine gave no launch code"
  case "$home" in
    "http://$address/#launch="*) code=${home#*#launch=} ;;
    *) fail "the engine gave no launch code" ;;
  esac
  proof=$(printf '%s' "$code" | python3 -c 'import hashlib, hmac, json, sys
token = json.load(open(sys.argv[1], "rb"))["instance"].encode()
code = hashlib.sha256(sys.stdin.read().encode()).hexdigest()
signed = "goblins-engine-proof:" + sys.argv[2] + code + sys.argv[3]
print(hmac.new(token, signed.encode(), hashlib.sha256).hexdigest())' "$record" "$NONCE" "$OPENING" 2>/dev/null) ||
    fail "the engine's record could not sign the shell's nonce"
  echo "code=$code"
  echo "proof=$proof"
}

# The installer scripts come from the signed Windows installer, never from the
# archive they verify. A version folder is never overwritten.
install_engine() {
  source=$(wslpath -u "$RESOURCES" 2>/dev/null) || fail "the installer files cannot be reached from Ubuntu"
  mkdir -p "$root/installer" || fail "the install folder cannot be created"
  cp "$source/install-development.py" "$source/release-manifest.py" "$root/installer/" ||
    fail "the installer is missing its install scripts"
  if [ ! -d "$root/versions/$COMMIT" ]; then
    stage=$(mktemp -d "$root/.desktop-stage-XXXXXX") || fail "the install folder is not writable"
    if cp "$source/$ARCHIVE" "$source/manifest.json" "$source/manifest.sig" "$source/release-key.pem" "$stage/"; then
      message=$(installer install --archive "$stage/$ARCHIVE" --commit "$COMMIT" \
        --key "$stage/release-key.pem" --manifest "$stage/manifest.json" \
        --signature "$stage/manifest.sig" 2>&1 >/dev/null)
      code=$?
    else
      message="the installer is missing the engine archive, its manifest, signature or key"
      code=1
    fi
    rm -rf "$stage"
    [ "$code" -eq 0 ] || fail "$message"
  fi
  if [ -n "$SELECTED" ]; then
    [ ! -e "$pending" ] || fail "an earlier engine switch has not finished"
    installer select --commit "$SELECTED" >/dev/null 2>&1 || fail "the previous engine could not be verified"
    copy=$(mktemp -d "$root/.before-switch-XXXXXX") || fail "the previous state could not be kept"
    printf '%s' "$SELECTED" > "$copy/previous" && printf '%s' "$COMMIT" > "$copy/candidate" ||
      fail "the engine versions could not be recorded"
    "$root/versions/$SELECTED/bin/goblinsd" --state-dir "$state" backup --to "$copy/state" </dev/null >/dev/null 2>&1 ||
      fail "the previous state could not be copied"
    mv -T "$copy" "$pending" || fail "the previous state could not be kept"
  fi
  message=$(installer select --commit "$COMMIT" 2>&1 >/dev/null) || fail "$message"
  echo "selected=$COMMIT"
}

place_herdr() {
  if [ -x "$herdr" ]; then
    echo "herdr=present"
    return
  fi
  source=$(wslpath -u "$RESOURCES" 2>/dev/null) || fail "the installer files cannot be reached from Ubuntu"
  mkdir -p "$root/herdr-core" || fail "the install folder cannot be created"
  stage=$(mktemp -d "$root/herdr-core/.stage-XXXXXX") || fail "the install folder is not writable"
  if ! cp "$source/$HERDR_ARCHIVE" "$stage/herdr.tar.gz"; then
    rm -rf "$stage"
    fail "the installer is missing Herdr Core"
  fi
  if ! printf '%s  %s\n' "$HERDR_SHA256" "$stage/herdr.tar.gz" | sha256sum --check --status; then
    rm -rf "$stage"
    fail "Herdr Core does not match its pinned SHA-256"
  fi
  if ! tar -xzf "$stage/herdr.tar.gz" -C "$stage" herdr-core || ! chmod 700 "$stage/herdr-core"; then
    rm -rf "$stage"
    fail "the Herdr Core archive cannot be unpacked"
  fi
  rm -f "$stage/herdr.tar.gz"
  if ! mv -T "$stage" "$root/herdr-core/$HERDR_VERSION"; then
    rm -rf "$stage"
    fail "Herdr Core cannot be placed beside the engine"
  fi
  echo "herdr=present"
}

rollback() {
  locate
  [ "$engine" = stopped ] || fail "the engine has not stopped"
  [ "$(head -c 64 "$pending/candidate")" = "$COMMIT" ] || fail "the interrupted engine changed"
  previous=$(head -c 64 "$pending/previous") || fail "the previous version was not recorded"
  installer select --commit "$previous" >/dev/null 2>&1 || fail "the previous engine could not be verified"
  "$root/versions/$previous/bin/goblinsd" --state-dir "$state" restore --from "$pending/state" </dev/null >/dev/null 2>&1 ||
    fail "the previous state could not be restored"
  cp "$pending/candidate" "$root/returned-engine.new" && mv -T "$root/returned-engine.new" "$root/returned-engine" ||
    fail "the returned version could not be recorded"
  rm -rf "$pending" || fail "the restored copy could not be retired"
  echo "rolled_back=yes"
}

confirm_update() {
  locate
  [ "$engine" = found ] && [ "$owner" = desktop ] &&
    [ "$binary" = "$root/versions/$COMMIT/bin/goblinsd" ] &&
    [ "$(head -c 64 "$pending/candidate")" = "$COMMIT" ] ||
    fail "the replacement engine did not confirm the switch"
  rm -rf "$pending" || fail "the previous copy could not be retired"
  echo "confirmed=yes"
}

# The launcher rechecks the selected version, then becomes the controller.
# Its output goes to a private log so the engine never depends on a Windows
# pipe that closes with the shell.
start() {
  mkdir -p "$state" || exit 73
  PATH="$HOME/.local/bin:$PATH"
  export PATH
  exec python3 "$root/installer/install-development.py" --root "$root" launch \
    --state-dir "$state" --hc "$herdr" >>"$state/desktop-engine.log" 2>&1 </dev/null
}

read_counts() {
  python3 -c 'import json, sys
value = json.load(sys.stdin)
print(*(int(value[name]) for name in ("turns", "queued_messages", "active_jobs", "queued_jobs")))' 2>/dev/null
}

work() {
  locate
  if [ "$engine" = stopped ]; then
    echo "work=not-running"
    return
  fi
  if [ "$engine" != found ]; then
    echo "work=unconfirmed"
    return
  fi
  answer=$(timeout 40 "$binary" --state-dir "$state" work 2>/dev/null </dev/null)
  code=$?
  if [ "$code" -eq 0 ] && counts=$(printf '%s' "$answer" | read_counts); then
    set -- $counts
    echo "work=running"
    echo "turns=$1"
    echo "queued_messages=$2"
    echo "active_jobs=$3"
    echo "queued_jobs=$4"
    return
  fi
  echo "work=unconfirmed"
}

update_engine() {
  locate
  [ "$engine" = found ] && [ "$owner" = desktop ] || fail "the installed engine could not be identified"
  version=$(timeout 10 "$binary" --version 2>/dev/null </dev/null) || fail "the installed version did not answer"
  if [ "$ACTION" = update-report ]; then
    [ "$version" = "goblinsd $EXPECTED" ] || fail "the engine version changed"
    printf '%s' "$REPORT" | timeout 10 "$binary" --state-dir "$state" internal-update-report >/dev/null 2>&1 ||
      fail "the engine did not accept the update record"
    echo "update=reported"
  elif [ "$version" = "goblinsd $EXPECTED" ]; then
    echo "update=current"
  elif [ -n "$PREVIOUS" ] && [ "$version" = "goblinsd $PREVIOUS" ]; then
    if timeout 40 "$binary" --state-dir "$state" stop --when-quiet >/dev/null 2>&1 </dev/null; then
      echo "update=waiting"
    else
      echo "update=manual"
    fi
  else
    fail "the installed engine has an unexpected version"
  fi
}

quiet_stop() {
  locate
  if [ "$engine" = stopped ]; then
    echo "quiet=not-running"
    return
  fi
  if [ "$engine" != found ]; then
    echo "quiet=unconfirmed"
    return
  fi
  if [ "$ACTION" = stop ] && [ "$owner" != desktop ]; then
    echo "quiet=not-owned"
    return
  fi
  answer=$(timeout 40 "$binary" --state-dir "$state" stop --if-quiet 2>/dev/null </dev/null)
  code=$?
  if [ "$code" -eq 0 ]; then
    echo "quiet=stopped"
    return
  fi
  if [ "$code" -eq 75 ] && counts=$(printf '%s' "$answer" | read_counts); then
    set -- $counts
    echo "quiet=busy"
    echo "turns=$1"
    echo "queued_messages=$2"
    echo "active_jobs=$3"
    echo "queued_jobs=$4"
    return
  fi
  echo "quiet=unconfirmed"
}

main() {
  cd "$HOME" || exit 70
  umask 077
  root="$HOME/$ROOT_REL"
  state="$HOME/$STATE_REL"
  pending="$root/pending-engine"
  herdr="$root/herdr-core/$HERDR_VERSION/herdr-core"
  echo "goblins-host=1"
  case "$ACTION" in
    probe) probe ;;
    status) status ;;
    open) open_home ;;
    install) install_engine ;;
    herdr) place_herdr ;;
    rollback) rollback ;;
    confirm-update) confirm_update ;;
    start) start ;;
    update-engine|update-report) update_engine ;;
    stop) quiet_stop ;;
    quiet-stop) quiet_stop ;;
    work) work ;;
    *) fail "unknown action" ;;
  esac
}
main
