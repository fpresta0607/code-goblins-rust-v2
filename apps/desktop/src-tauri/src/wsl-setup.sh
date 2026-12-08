fail() {
  printf 'error=%s\n' "$(printf '%s' "$1" | tr '\n' ' ')"
  exit 1
}

first_interactive() {
  getent passwd |
    awk -F: '$3 >= 1000 && $3 < 60000 && $7 !~ /(nologin|false|sync)$/ { print $3, $1 }' |
    sort -n | head -n 1 | cut -d' ' -f2
}

account() {
  printf 'uid=%s\n' "$(id -u)"
  printf 'user=%s\n' "$(id -un 2>/dev/null)"
  printf 'interactive=%s\n' "$(first_interactive)"
}

create_user() {
  existing=$(first_interactive)
  if [ -n "$existing" ]; then
    printf 'user=%s\n' "$existing"
    return
  fi
  if getent passwd "$NAME" >/dev/null; then
    fail "the Linux user name $NAME is already taken"
  fi
  message=$(useradd --create-home --shell /bin/bash --groups adm,cdrom,sudo,dip,plugdev "$NAME" 2>&1) ||
    fail "$message"
  printf 'user=%s\n' "$NAME"
}

install_packages() {
  DEBIAN_FRONTEND=noninteractive
  export DEBIAN_FRONTEND
  message=$(apt-get update 2>&1 >/dev/null) || fail "$(printf '%s' "$message" | tail -n 1)"
  set -f
  message=$(apt-get install -y $PACKAGES 2>&1 >/dev/null) || fail "$(printf '%s' "$message" | tail -n 1)"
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
