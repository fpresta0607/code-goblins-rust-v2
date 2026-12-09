#!/usr/bin/env bash
set -euo pipefail
# Settles on a Mac what "Design for the macOS sandbox" in
# docs/development-handoff.md lists as not established, one line each:
# FACT <name>: yes|no|unknown | <evidence>. A "no" is a finding, so the
# script fails only when it breaks itself.
work="$(mktemp -d "${RUNNER_TEMP:-/tmp}/goblins-sandbox-facts.XXXXXX")"
work="$(cd "$work" && pwd -P)"
canary="$(mktemp "$HOME/goblins-sandbox-canary.XXXXXX")"
printf '%s\n' 'goblins sandbox canary' >"$canary"
background=""
cleanup() {
  local status="$?"
  set +e
  if [ -n "$background" ]; then kill -KILL "$background" 2>/dev/null; fi
  rm -rf "$work" "$canary"
  exit "$status"
}
trap cleanup EXIT

ran_status=0
ran_output=""
run() {
  local seconds="$1"
  shift
  if ran_output="$(perl -e 'alarm shift @ARGV; exec { $ARGV[0] } @ARGV or die "cannot run $ARGV[0]: $!\n"' "$seconds" "$@" </dev/null 2>&1)"; then
    ran_status=0
  else
    ran_status="$?"
  fi
  ran_output="$(printf '%s' "$ran_output" | tr '\n\t' '  ' | cut -c 1-300)"
  if [ "$ran_status" -eq 142 ]; then ran_output="no answer within ${seconds}s ${ran_output}"; fi
}
said() { printf 'exit %s%s' "$ran_status" "${ran_output:+: $ran_output}"; }
sandboxed() { run 30 /usr/bin/sandbox-exec "$@"; }

counted_yes=0
counted_no=0
counted_unknown=0
current=""
answer() {
  case "$1" in
    yes) counted_yes="$((counted_yes + 1))" ;;
    no) counted_no="$((counted_no + 1))" ;;
    *) counted_unknown="$((counted_unknown + 1))" ;;
  esac
  printf 'FACT %s: %s | %s\n' "$current" "$1" "$2"
}

allow_all='(version 1)(allow default)'
base='(version 1)
(deny default)
(allow process-exec process-fork)
(allow file-read*)
(allow sysctl-read)
(allow file-write-data (literal "/dev/null"))'

sandbox_exec_takes_parameters() {
  run 10 /bin/ls -l /usr/bin/sandbox-exec
  local listing
  listing="$(said)"
  sandboxed -p "$allow_all" /usr/bin/true
  plain_status="$ran_status"
  plain="$(said)"
  mkdir "$work/parameters"
  local profile="$allow_all"'(deny file-write* (subpath (param "DENIED")))'
  sandboxed -D "DENIED=$work/parameters" -p "$profile" /usr/bin/touch "$work/parameters/file"
  local inside_status="$ran_status" inside
  inside="$(said)"
  sandboxed -D "DENIED=$work/parameters" -p "$profile" /usr/bin/touch "$work/outside"
  local outside_status="$ran_status" outside
  outside="$(said)"
  local evidence="ls -l: $listing; /usr/bin/true under (allow default) given with -p: $plain; touch in the folder a -D parameter denies: $inside; touch outside it: $outside"
  if [ "$plain_status" -eq 0 ] && [ "$inside_status" -ne 0 ] && [ ! -e "$work/parameters/file" ] && [ "$outside_status" -eq 0 ]; then
    answer yes "$evidence"
  elif [ "$plain_status" -ne 0 ] || [ -e "$work/parameters/file" ]; then
    answer no "$evidence"
  else
    answer unknown "$evidence"
  fi
}

later_deny_beats_earlier_allow() {
  local folder="$work/order"
  mkdir "$folder"
  local profile="$base"'
(allow file-write* (subpath (param "FOLDER")))
(deny file-write* (literal (param "FILE")))'
  sandboxed -D "FOLDER=$folder" -D "FILE=$folder/denied" -p "$profile" /usr/bin/touch "$folder/allowed"
  local allowed_status="$ran_status" allowed
  allowed="$(said)"
  sandboxed -D "FOLDER=$folder" -D "FILE=$folder/denied" -p "$profile" /usr/bin/touch "$folder/denied"
  local denied
  denied="$(said)"
  sandboxed -D "FOLDER=$folder" -D "FILE=$folder/reverse" -p "$base"'
(deny file-write* (subpath (param "FOLDER")))
(allow file-write* (literal (param "FILE")))' /usr/bin/touch "$folder/reverse"
  local evidence="deny default, then allow a folder, then deny one file in it: touch another file $allowed; touch the denied file $denied; the reverse order, deny the folder then allow one file, touch that file $(said)"
  if [ "$allowed_status" -eq 0 ] && [ ! -e "$folder/denied" ]; then
    answer yes "$evidence"
  elif [ -e "$folder/denied" ]; then
    answer no "$evidence"
  else
    answer unknown "$evidence"
  fi
}

form_result=""
form_holds=no
form_contents=no
try_root_deny() {
  local operation="$1" place="$work/$2"
  mkdir -p "$place/root/inside" "$place/empty"
  local profile="$base"'
(allow file-write* (subpath (param "PLACE")))
('"deny $operation"' (literal (param "ROOT")) (literal (param "EMPTY")))'
  local parameters=(-D "PLACE=$place" -D "ROOT=$place/root" -D "EMPTY=$place/empty" -p "$profile")
  sandboxed "${parameters[@]}" /bin/sh -c 'printf x > "$1/file" && mkdir "$1/folder" && mv "$1/file" "$1/folder/file" && rm "$1/folder/file" && rmdir "$1/folder"' sh "$place/root"
  local contents_status="$ran_status" contents
  contents="$(said)"
  sandboxed "${parameters[@]}" /bin/rmdir "$place/empty"
  local removed
  removed="$(said)"
  sandboxed "${parameters[@]}" /bin/mv "$place/root" "$place/moved"
  form_result="($operation on the root) writing, moving and removing inside the root: $contents; rmdir of an empty root: $removed; mv of the root: $(said)"
  form_contents=no
  if [ "$contents_status" -eq 0 ]; then form_contents=yes; fi
  form_holds=no
  if [ "$form_contents" = yes ] && [ -d "$place/root" ] && [ ! -e "$place/moved" ] && [ -d "$place/empty" ]; then form_holds=yes; fi
}

root_rename_deny_holds() {
  try_root_deny file-write-unlink unlink
  local unlink_result="$form_result" unlink_holds="$form_holds" unlink_contents="$form_contents"
  try_root_deny 'file-write*' write
  local evidence="$unlink_result; $form_result"
  if [ "$unlink_holds" = yes ] || [ "$form_holds" = yes ]; then
    answer yes "$evidence"
  elif [ "$unlink_contents" = yes ] && [ "$form_contents" = yes ]; then
    answer no "$evidence"
  else
    answer unknown "$evidence"
  fi
}

nested_sandbox_exec_runs() {
  sandboxed -p "$allow_all" /usr/bin/sandbox-exec -p "$allow_all" /usr/bin/true
  local open_status="$ran_status" open
  open="$(said)"
  sandboxed -p "$base" /usr/bin/sandbox-exec -p "$allow_all" /usr/bin/true
  local evidence="a second sandbox-exec inside (allow default): $open; inside the deny default base: $(said)"
  if [ "$open_status" -eq 0 ]; then
    answer yes "$evidence"
  elif [ "$open_status" -eq 142 ]; then
    answer unknown "$evidence"
  else
    answer no "$evidence"
  fi
}

program=""
exercise() {
  case "$program" in
    /usr/bin/top) "$@" "$program" -l 1 -n 0 ;;
    *) "$@" "$program" ;;
  esac
}

setuid_program_refused() {
  run 30 /usr/bin/find /usr/bin -perm -4000 -type f
  local found="$ran_output" candidate
  program=""
  for candidate in /usr/bin/atq /usr/bin/quota /usr/bin/top; do
    if [ -u "$candidate" ] && [ -x "$candidate" ]; then
      program="$candidate"
      break
    fi
  done
  if [ -z "$program" ]; then
    answer unknown "none of /usr/bin/atq, /usr/bin/quota and /usr/bin/top is setuid; setuid programs in /usr/bin: $found"
    return
  fi
  local profile='(version 1)
(deny default)
(allow process-exec (subpath (param "FOLDER")))
(allow process-fork)
(allow file-read*)
(allow sysctl-read)
(allow file-write-data (literal "/dev/null"))'
  exercise run 30
  local outside_status="$ran_status" outside
  outside="$(said)"
  sandboxed -D "FOLDER=/usr/bin" -p "$profile" /usr/bin/true
  local control_status="$ran_status" control
  control="$(said)"
  exercise sandboxed -D "FOLDER=/usr/bin" -p "$profile"
  local evidence="setuid programs in /usr/bin: $found; $program outside a sandbox: $outside; /usr/bin/true under deny default with process-exec allowed for /usr/bin: $control; $program under the same profile: $(said)"
  if [ "$outside_status" -ne 0 ] || [ "$control_status" -ne 0 ]; then
    answer unknown "$evidence"
  elif [ "$ran_status" -eq 0 ]; then
    answer no "$evidence"
  else
    case "$ran_output" in
      *execvp*) answer yes "$evidence" ;;
      *) answer unknown "$evidence" ;;
    esac
  fi
}

same_sandbox_separates_launches() {
  local profile="$base"'
(allow signal (target same-sandbox))
(allow file-write* (subpath (param "WORK")))'
  local marker="$work/first.pid" deadline="$((SECONDS + 15))"
  perl -e 'alarm shift @ARGV; exec { $ARGV[0] } @ARGV' 120 /usr/bin/sandbox-exec -D "WORK=$work" -p "$profile" \
    /bin/sh -c 'printf "%s\n" "$$" > "$1"; exec /bin/sleep 110' sh "$marker" </dev/null >/dev/null 2>&1 &
  background="$!"
  while [ ! -s "$marker" ] && kill -0 "$background" 2>/dev/null && [ "$SECONDS" -lt "$deadline" ]; do sleep 0.2; done
  if [ ! -s "$marker" ]; then
    answer unknown "the first sandbox wrote no pid within 15 seconds"
    return
  fi
  local first
  first="$(cat "$marker")"
  sandboxed -D "WORK=$work" -p "$profile" /bin/sh -c 'kill -TERM "$1"' sh "$first"
  local across_status="$ran_status" across fate=ended
  across="$(said)"
  if kill -0 "$first" 2>/dev/null; then fate=survived; fi
  sandboxed -D "WORK=$work" -p "$profile" /bin/sh -c '/bin/sleep 60 >/dev/null 2>&1 & kill -TERM "$!"'
  local within_status="$ran_status"
  local evidence="both launched with the same profile allowing signal (target same-sandbox); the second sending TERM to the first: $across, and the first $fate; a TERM within one sandbox: $(said)"
  kill -KILL "$first" "$background" 2>/dev/null || true
  wait "$background" 2>/dev/null || true
  background=""
  if [ "$fate" = ended ]; then
    answer no "$evidence"
  elif [ "$within_status" -eq 0 ] && [ "$across_status" -ne 0 ]; then
    answer yes "$evidence"
  else
    answer unknown "$evidence"
  fi
}

ioctl_rule=""
ioctl_command_rule_compiles() {
  local hexadecimal='(deny file-ioctl (ioctl-command #x80017472))' decimal='(deny file-ioctl (ioctl-command 2147578994))'
  sandboxed -p "$allow_all$hexadecimal" /usr/bin/true
  local hexadecimal_status="$ran_status" evidence
  evidence="TIOCSTI as #x80017472: $(said)"
  sandboxed -p "$allow_all$decimal" /usr/bin/true
  evidence="$evidence; as 2147578994: $(said)"
  ioctl_rule=""
  if [ "$hexadecimal_status" -eq 0 ]; then
    ioctl_rule="$hexadecimal"
  elif [ "$ran_status" -eq 0 ]; then
    ioctl_rule="$decimal"
  fi
  if [ -n "$ioctl_rule" ]; then answer yes "$evidence"; else answer no "$evidence"; fi
}

ioctl_rule_stops_terminal_input() {
  if [ -z "$ioctl_rule" ]; then
    answer unknown "no ioctl-command rule compiled"
    return
  fi
  local inject='import fcntl, termios; fcntl.ioctl(0, termios.TIOCSTI, b" "); print("TIOCSTI accepted")'
  sandboxed -p "$allow_all" /usr/bin/script -q /dev/null /usr/bin/python3 -c "$inject"
  local control="$ran_output" evidence
  evidence="TIOCSTI on a pseudo-terminal under (allow default): $(said)"
  sandboxed -p "$allow_all$ioctl_rule" /usr/bin/script -q /dev/null /usr/bin/python3 -c "$inject"
  evidence="$evidence; with $ioctl_rule: $(said)"
  case "$control|$ran_output" in
    *"TIOCSTI accepted"*"|"*"TIOCSTI accepted"*) answer no "$evidence" ;;
    *"TIOCSTI accepted"*"|"*) answer yes "$evidence" ;;
    *) answer unknown "$evidence" ;;
  esac
}

fixed_home="$work/fixed-home"
fixed_home_moves_foundation_home() {
  local script='ObjC.import("Foundation"); $.NSHomeDirectory().js'
  run 20 /usr/bin/osascript -l JavaScript -e "$script"
  local evidence="NSHomeDirectory without CFFIXED_USER_HOME: $(said)"
  run 20 /usr/bin/env CFFIXED_USER_HOME="$fixed_home" /usr/bin/osascript -l JavaScript -e "$script"
  local moved_status="$ran_status" moved="$ran_output"
  evidence="$evidence; with CFFIXED_USER_HOME=$fixed_home: $(said)"
  if [ "$moved_status" -eq 0 ] && [ "${moved#*"$fixed_home"}" != "$moved" ]; then
    answer yes "$evidence"
  elif [ "$moved_status" -eq 0 ]; then
    answer no "$evidence"
  else
    answer unknown "$evidence"
  fi
}

fixed_home_moves_preferences() {
  local domain="dev.goblins.sandbox-facts"
  mkdir -p "$fixed_home/Library/Preferences"
  cat >"$fixed_home/Library/Preferences/$domain.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>probe</key><string>from-the-fixed-home</string></dict></plist>
PLIST
  run 20 /usr/bin/defaults read "$domain" probe
  local control_status="$ran_status" evidence
  evidence="defaults read $domain probe without CFFIXED_USER_HOME: $(said)"
  run 20 /usr/bin/env CFFIXED_USER_HOME="$fixed_home" /usr/bin/defaults read "$domain" probe
  local moved_status="$ran_status" moved="$ran_output"
  evidence="$evidence; with it: $(said)"
  sandboxed -p "$base"'
(allow user-preference-read)' /usr/bin/env CFFIXED_USER_HOME="$fixed_home" /usr/bin/defaults read "$domain" probe
  evidence="$evidence; with it inside the deny default base allowing user-preference-read: $(said)"
  if [ "$control_status" -ne 0 ] && [ "$moved_status" -eq 0 ] && [ "$moved" = from-the-fixed-home ]; then
    answer yes "$evidence"
  elif [ "$control_status" -ne 0 ] && [ "$moved_status" -ne 0 ]; then
    answer no "$evidence"
  else
    answer unknown "$evidence"
  fi
}

temporary_suffix_moves_temporary_folder() {
  local suffix="goblins-sandbox-facts"
  run 10 /usr/bin/getconf DARWIN_USER_TEMP_DIR
  local normal_status="$ran_status" normal="$ran_output" evidence
  evidence="getconf DARWIN_USER_TEMP_DIR: $(said)"
  run 10 /usr/bin/env DIRHELPER_USER_DIR_SUFFIX="$suffix" /usr/bin/getconf DARWIN_USER_TEMP_DIR
  local moved_status="$ran_status" moved="$ran_output"
  evidence="$evidence; with DIRHELPER_USER_DIR_SUFFIX=$suffix: $(said)"
  sandboxed -p "$base" /usr/bin/env DIRHELPER_USER_DIR_SUFFIX="$suffix" /usr/bin/getconf DARWIN_USER_TEMP_DIR
  evidence="$evidence; with it inside the deny default base: $(said)"
  if [ "$normal_status" -ne 0 ] || [ "$moved_status" -ne 0 ]; then
    answer unknown "$evidence"
  elif [ "$moved" != "$normal" ] && [ "${moved#*"$suffix"}" != "$moved" ]; then
    answer yes "$evidence"
  else
    answer no "$evidence"
  fi
}

https_needs_only_the_trust_agent() {
  local trust="$base"'
(allow network*)
(allow mach-lookup (global-name "com.apple.trustd") (global-name "com.apple.trustd.agent"))'
  local open="$base"'
(allow network*)
(allow mach-lookup)'
  local client evidence="" verdict="" trusted_status
  set --
  run 20 /usr/bin/xcrun --find git
  if [ "$ran_status" -eq 0 ]; then set -- "$ran_output"; else evidence="xcrun --find git: $(said); "; fi
  if [ -x /opt/homebrew/bin/git ]; then set -- "$@" /opt/homebrew/bin/git; fi
  for client in "$@"; do
    run 60 /usr/bin/sandbox-exec -p "$trust" /usr/bin/env GIT_TERMINAL_PROMPT=0 "$client" ls-remote https://github.com/git/git.git HEAD
    trusted_status="$ran_status"
    evidence="$evidence$client ls-remote over https with only the trust agent: $(said)"
    run 60 /usr/bin/sandbox-exec -p "$open" /usr/bin/env GIT_TERMINAL_PROMPT=0 "$client" ls-remote https://github.com/git/git.git HEAD
    evidence="$evidence, with every Mach service: $(said); "
    if [ "$trusted_status" -ne 0 ] && [ "$ran_status" -eq 0 ]; then verdict=no; fi
    if [ "$trusted_status" -ne 0 ] && [ "$ran_status" -ne 0 ] && [ -z "$verdict" ]; then verdict=unknown; fi
  done
  run 60 /usr/bin/sandbox-exec -p "$trust" /usr/bin/curl --silent --show-error --max-time 40 --output /dev/null https://github.com/
  evidence="$evidence/usr/bin/curl with only the trust agent: $(said)"
  if [ "$#" -eq 0 ]; then verdict=unknown; fi
  answer "${verdict:-yes}" "$evidence"
}

sandbox_exec_execs_in_place() {
  local marker="$work/in-place.pid" status=0
  perl -e 'alarm shift @ARGV; exec { $ARGV[0] } @ARGV' 30 /usr/bin/sandbox-exec -p "$allow_all" \
    /bin/sh -c 'printf "%s\n" "$$" > "$1"' sh "$marker" </dev/null &
  local launched="$!"
  wait "$launched" || status="$?"
  if [ ! -s "$marker" ]; then
    answer unknown "the sandboxed shell wrote no pid; the launch exited $status"
    return
  fi
  local inside
  inside="$(cat "$marker")"
  local evidence="the launched process was pid $launched and the sandboxed shell saw pid $inside"
  if [ "$inside" = "$launched" ]; then answer yes "$evidence"; else answer no "$evidence"; fi
}

deny_default_hides_the_runner_home() {
  local profile='(version 1)
(deny default)
(allow process-exec process-fork)
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read* (subpath "/usr") (subpath "/bin") (subpath "/sbin") (subpath "/System") (subpath "/Library/Apple") (subpath "/private/var/db/dyld") (subpath "/private/etc") (subpath "/dev"))
(allow file-write-data (literal "/dev/null"))'
  run 10 /bin/cat "$canary"
  local control_status="$ran_status" evidence
  evidence="reads allowed only under /usr /bin /sbin /System /Library/Apple /private/var/db/dyld /private/etc /dev; cat of a file in the runner's home outside a sandbox: $(said)"
  sandboxed -p "$profile" /usr/bin/true
  local true_status="$ran_status"
  evidence="$evidence; /usr/bin/true inside: $(said)"
  sandboxed -p "$profile" /bin/cat "$canary"
  evidence="$evidence; cat of that file inside: $(said)"
  if [ "$ran_status" -eq 0 ]; then
    answer no "$evidence"
  elif [ "$control_status" -eq 0 ] && [ "$true_status" -eq 0 ]; then
    answer yes "$evidence"
  else
    answer unknown "$evidence"
  fi
}

keychain_lookup_fails_without_a_prompt() {
  local absent="goblins-sandbox-facts-absent-$$"
  run 20 /usr/bin/security find-generic-password -s "$absent"
  local evidence="lookup of an absent item outside a sandbox: $(said)"
  run 20 /usr/bin/sandbox-exec -p "$base" /usr/bin/security find-generic-password -s "$absent"
  evidence="$evidence; inside the deny default base, which allows no Mach service: $(said)"
  if [ "$ran_status" -eq 0 ] || [ "$ran_status" -eq 142 ]; then answer no "$evidence"; else answer yes "$evidence"; fi
}

printf 'INFO macOS %s build %s on %s\n' "$(sw_vers -productVersion)" "$(sw_vers -buildVersion)" "$(uname -m)"
run 10 /usr/bin/csrutil status
printf 'INFO csrutil status: %s\n' "$(said)"
printf 'INFO the deny default base profile: %s\n' "$(printf '%s' "$base" | tr '\n' ' ')"
plain_status=1
plain=""
current=sandbox-exec-takes-parameters
sandbox_exec_takes_parameters
for check in later_deny_beats_earlier_allow root_rename_deny_holds nested_sandbox_exec_runs setuid_program_refused \
  same_sandbox_separates_launches ioctl_command_rule_compiles ioctl_rule_stops_terminal_input \
  fixed_home_moves_foundation_home fixed_home_moves_preferences temporary_suffix_moves_temporary_folder \
  https_needs_only_the_trust_agent sandbox_exec_execs_in_place deny_default_hides_the_runner_home \
  keychain_lookup_fails_without_a_prompt; do
  current="${check//_/-}"
  if [ "$plain_status" -eq 0 ]; then
    "$check"
  else
    answer unknown "sandbox-exec did not run /usr/bin/true under (allow default): $plain"
  fi
done
printf 'SUMMARY %s yes, %s no, %s unknown\n' "$counted_yes" "$counted_no" "$counted_unknown"
