fail() {
  printf 'error=%s\n' "$(printf '%s' "$1" | tr '\n' ' ')"
  exit 1
}

first_interactive() {
  getent passwd |
    awk -F: '$3 >= 1000 && $3 < 60000 && $7 !~ /(nologin|false|sync)$/ { print $3, $1 }' |
    sort -n | head -n 1 | cut -d' ' -f2
}

taken_names() {
  { getent passwd; getent group; } | cut -d: -f1 | sort -u | tr '\n' ',' | sed 's/,$//'
}

is_taken() {
  getent passwd "$1" >/dev/null || getent group "$1" >/dev/null
}

account() {
  printf 'uid=%s\n' "$(id -u)"
  printf 'user=%s\n' "$(id -un 2>/dev/null)"
  printf 'interactive=%s\n' "$(first_interactive)"
  printf 'taken=%s\n' "$(taken_names)"
  for name in git python3 bwrap node npx openssl Xvfb pasta; do
    found=$(command -v "$name" 2>/dev/null) || found=
    case "$found" in
      '' | /mnt/*) echo "tool.$name=missing" ;;
      *) echo "tool.$name=present" ;;
    esac
  done
}

create_user() {
  existing=$(first_interactive)
  if [ -n "$existing" ]; then
    printf 'user=%s\n' "$existing"
    return
  fi
  if is_taken "$NAME"; then
    fail "the Linux user name $NAME is already taken"
  fi
  message=$(useradd --create-home --shell /bin/bash "$NAME" 2>&1 </dev/null) || fail "$message"
  printf 'user=%s\n' "$NAME"
}

install_packages() {
  DEBIAN_FRONTEND=noninteractive
  export DEBIAN_FRONTEND
  message=$(apt-get update 2>&1 >/dev/null </dev/null) || fail "$(printf '%s' "$message" | tail -n 1)"
  set -f
  message=$(apt-get install -y --no-install-recommends -o Dpkg::Options::=--force-confold $PACKAGES 2>&1 >/dev/null </dev/null) ||
    fail "$(printf '%s' "$message" | tail -n 1)"
  echo "installed=yes"
}

main() {
  umask 022
  echo "goblins-host=1"
  case "$ACTION" in
    account) account ;;
    user) create_user ;;
    packages) install_packages ;;
    *) fail "unknown action" ;;
  esac
}
main
