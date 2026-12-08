#!/bin/sh
set -eu

fail() {
    printf 'check-models: %s\n' "$1" >&2
    exit 1
}

root=$(cd "$(dirname "$0")/.." && pwd)
specs="$root/specs/tla"
java_command=${JAVA:-java}

if [ -n "${TLA_TOOLS_JAR:-}" ]; then
    [ -f "$TLA_TOOLS_JAR" ] || fail "TLC is missing: TLA_TOOLS_JAR names $TLA_TOOLS_JAR, which is not a file"
    command -v "$java_command" >/dev/null 2>&1 || fail "Java is missing: install a Java runtime or set JAVA to one"
    run_tlc() {
        "$java_command" -XX:+UseParallelGC -cp "$TLA_TOOLS_JAR" tlc2.TLC "$@"
    }
elif command -v tlc >/dev/null 2>&1; then
    run_tlc() {
        tlc "$@"
    }
else
    fail "TLC is missing: set TLA_TOOLS_JAR to tla2tools.jar or put tlc on PATH"
fi

set -- "$specs"/*.cfg
[ -f "$1" ] || fail "no model configuration in $specs"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failures=0
for config in "$specs"/*.cfg; do
    module=$(basename "$config" .cfg)
    [ -f "$specs/$module.tla" ] || fail "$config has no module $module.tla beside it"
    run="$work/$module"
    mkdir "$run"
    cp "$specs"/*.tla "$config" "$run"/
    printf '== %s\n' "$module"
    if (cd "$run" && run_tlc -workers auto -metadir "$run/states" -config "$module.cfg" "$module.tla") >"$run/output.txt" 2>&1; then
        status=0
    else
        status=$?
    fi
    cat "$run/output.txt"
    if [ "$status" -eq 126 ] || [ "$status" -eq 127 ]; then
        fail "Java is missing or cannot run TLC (exit $status)"
    fi
    if [ "$status" -ne 0 ] || ! grep -q '^Model checking completed. No error has been found.$' "$run/output.txt"; then
        printf 'check-models: %s failed (TLC exit %s)\n' "$module" "$status" >&2
        failures=$((failures + 1))
    fi
done

[ "$failures" -eq 0 ] || fail "$failures model(s) failed"
printf 'check-models: every model passed\n'
