#!/bin/sh
set -eu

policy=/usr/share/code-goblins/code-goblins.apparmor
profile=/etc/apparmor.d/code-goblins
case "$1" in
    configure)
        test -f /etc/apparmor.d/abi/4.0 || exit 0
        test -e /proc/sys/kernel/apparmor_restrict_unprivileged_userns || exit 0
        if [ ! -e "$profile" ] && [ ! -L "$profile" ]; then
            ln -s "$policy" "$profile"
        fi
        if [ "$(readlink "$profile")" = "$policy" ] && [ ! -L /etc/apparmor.d/disable/code-goblins ]; then
            apparmor_parser -r "$profile"
        fi
        ;;
    remove)
        if [ "$(readlink "$profile")" = "$policy" ]; then
            if grep -qs '^code-goblins ' /sys/kernel/security/apparmor/profiles; then
                apparmor_parser -R "$profile"
            fi
            unlink "$profile"
        fi
        ;;
esac
