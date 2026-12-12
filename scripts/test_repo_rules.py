import functools
import json
import math
import plistlib
import re
import subprocess
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RECORD_PATH = Path(__file__).with_name("repo-rules.json")
RECORD_TEXT = RECORD_PATH.read_bytes().decode("utf-8").replace("\r\n", "\n")
RECORD = json.loads(RECORD_TEXT)

EM_DASH = "\u2014"
LOCK_FILES = ("Cargo.lock", "package-lock.json")
PROCESS_CREATION = re.compile(r"\bCommand::new\(")
ENGINE_SLEEP = re.compile(r"\b(?:thread|time)::sleep\(")
WEB_TIMER = re.compile(r"\b(?:setTimeout|setInterval)\(")
EARLY_EXIT_READER = re.compile(
    r"(?<!\|)\|(?!\|)\s*((?:head\b|grep\b(?:\s+-\S+)*?\s+(?:-[A-Za-z]*[qm]|--quiet|--max-count))[^\n;|)]*)")
SCRIPTED_WINDOW = re.compile(r"\bwindow\.open\(")
TOOL_DIRECTIVES = ("// SAFETY", "/// <reference")
SOURCE_CHECK_SCRIPTS = ("scripts/check.sh", "scripts/package-dev.sh")
SOURCE_CHECK_NEEDS = ("dbus-daemon", "gnome-keyring", "libsecret-tools", "libglib2.0-bin", "bubblewrap", "xvfb", "passt",
                      "kernel.apparmor_restrict_unprivileged_userns=0")
WORKFLOW_JOB = re.compile(r"^  ([\w-]+):\n((?:(?: {4}.*)?\n)*)", re.M)
WORKFLOW_STEP = re.compile(r"^      - ", re.M)
MAC_SIGNING_JOB = "macos-sign"
MAC_DECISION_STEP_ID = "keychain"
MAC_ARTIFACTS = ("macos-update", "macos-disk-image")
MAC_SIGNING_COMMANDS = ("codesign", "notarytool", "stapler", "hdiutil", "actions/upload-artifact@")
MAC_SIGNED = "steps.keychain.outputs.mac == 'included'"
MAC_INCLUDED = "needs.macos-sign.outputs.mac == 'included'"
MAC_DECISIONS = ("true/company/included", "true/individual/included", "false/company/included", "false/individual/absent")
MAC_DECISION_PRERELEASE = "PRERELEASE: ${{ needs.gate.outputs.prerelease }}"
MAC_DECISION_BINDINGS = ("SIGNER: ${{ needs.macos-sign.outputs.signer }}", "MAC: ${{ needs.macos-sign.outputs.mac }}")
MAC_DECISION_CHECK = re.compile(
    r'^ *case "\$PRERELEASE/\$SIGNER/\$MAC" in\n'
    rf" *{re.escape(' | '.join(MAC_DECISIONS))}\) ;;\n"
    r" *\*\)\n(?: *echo [^\n]*\n)? *exit 1\n *;;\n *esac\n"
    r' *echo "MAC=\$MAC" >> "\$GITHUB_ENV"$', re.M)
PRODUCT_VERSION_FIELDS = (
    ("Cargo.toml", ("workspace", "package", "version")),
    ("apps/desktop/src-tauri/Cargo.toml", ("package", "version")),
    ("apps/desktop/src-tauri/tauri.conf.json", ("version",)),
    ("apps/web/package.json", ("version",)),
    ("apps/web/package-lock.json", ("version",)),
    ("apps/web/package-lock.json", ("packages", "", "version")),
)
INSTALLER_OBJECT = re.compile(r"\$(\w+) = (?:Invoke-ComMethod|Get-ComProperty) \$\w+ '(?:OpenView|Fetch|ColumnInfo)'")
DESKTOP_SMOKE_SCRIPTS = ("scripts/native-desktop-smoke.sh", "scripts/native-desktop-smoke-macos.sh")
UNIX_SHELL_REASON_SOURCES = ("apps/desktop/src-tauri/src/status.rs", "apps/desktop/src-tauri/src/engine_unix.rs")
WAITED_WINDOW_TITLE = re.compile(r"capture_window '([^']+)'")
SHELL_PROBLEM_REASON = re.compile(r'(?:Self|Problem)::new\(\s*"[a-z-]+",\s*"([^"]+)"')
MAC_ENTITLEMENTS = "apps/desktop/src-tauri/Entitlements.plist"
MAC_INFO = "apps/desktop/src-tauri/Info.plist"
RELEASE_WORKFLOW = ".github/workflows/release.yml"
MICROPHONE_ENTITLEMENT = "com.apple.security.device.audio-input"
MICROPHONE_USAGE = "NSMicrophoneUsageDescription"
HARDENED_APP_SIGNING = re.compile(r'^[ \t]*codesign\b[^\n]*--options runtime[^\n]*"\$app"[ \t]*$', re.M)
PINNED_MAC_ENTITLEMENTS = {MICROPHONE_ENTITLEMENT: True}
PINNED_ENTITLEMENTS_WRITE = re.compile(r"""^( *)cat > "\$entitlements" <<'EOF'\n(.*?)^\1EOF$""", re.M | re.S)
ENTITLEMENTS_READ_BACK = (
    "codesign --display --entitlements - --xml \"$1\" 2>/dev/null | python3 -I -c 'import json, plistlib, sys; "
    "data = sys.stdin.buffer.read(); signed = plistlib.loads(data) if data.strip() else {}; "
    "sys.exit(plistlib.dumps(signed) != plistlib.dumps(json.loads(sys.argv[1])))' \"$2\"")
HEREDOC_START = re.compile(r"""(?<!<)<<-?[ \t]*(["']?)([A-Za-z_]\w*)\1""")
QUOTED_SHELL_TEXT = re.compile(r"\"(?:\\.|[^\"\\])*\"|'[^']*'")
ENTITLEMENTS_FUNCTION_START = re.compile(r"^ *(?:function +)?entitled *(?:\( *\))? *\{", re.M)
ENTITLEMENTS_READ_BACK_FUNCTION = re.compile(rf"^ *entitled\(\) \{{\n *{re.escape(ENTITLEMENTS_READ_BACK)}\n *\}}$", re.M)
RELEASE_WORKFLOWS =(RELEASE_WORKFLOW, ".github/workflows/sign-windows-file.yml",
                     ".github/workflows/check-windows-installer-content.yml")
JOB_PRIVILEGE = re.compile(r"^    environment:|^    permissions:.*\bwrite|^      [\w-]+: write$", re.M)
JOB_SECRETS = re.compile(r"\bsecrets(?:\.|\[|\s*\)|:\s*inherit)")
LOCAL_WORKFLOW_CALL = re.compile(r"""^    uses:\s*["']?\s*\./(\.github/workflows/[\w.-]+\.ya?ml)""", re.M)
READ_BY_CALLED = re.compile(r"\bsecrets\.([A-Z][A-Z0-9_]*)")
DECLARED_BLOCK = re.compile(r"^  workflow_call:\n(?:(?: {4}.*)?\n)*?    secrets:\n((?: {6}.*\n)+)", re.M)
DECLARED_NAME = re.compile(r"^      ([A-Z][A-Z0-9_]*):", re.M)
PASSED_BY_NAME = re.compile(r"^      ([A-Z][A-Z0-9_]*): \$\{\{ secrets\.\1 \}\}$", re.M)
REPOSITORY_CODE = re.compile("|".join([
    r"actions/checkout@",
    r"""uses:\s*["']?\s*\./""",
    r"\bscripts/",
    r"[\w.-]+\.(?:py|sh|ps1|mjs|js)\b",
    r"(?<![\w./$}-])\./[\w./-]+",
    r"\bgit\s+clone\b",
    r"\bgh\s+repo\s+clone\b",
    r"\b(?:curl|wget)\b[^\n]*\|\s*(?:sudo\s+)?(?:ba|z|da)?sh\b",
    r"\$\(\s*(?:curl|wget)\b",
    r"\b(?:ba|z|da)?sh\s+<\(",
]))
IDENTITY_CHECK_SCRIPT = "signing-identity.py"
IDENTITY_CHECK_BINDING = "IDENTITY_CHECK_SHA256: ${{ needs.gate.outputs.identity_check_sha256 }}"
IDENTITY_CHECK_GUARD = re.compile(
    r"""^ *actual="\$\(shasum -a 256 signing-identity\.py \| cut -d ' ' -f 1\)"\n"""
    r' *if \[\[ "\$actual" != "\$IDENTITY_CHECK_SHA256" \]\]; then\n(?: *echo [^\n]*\n)? *exit 1\n *fi$', re.M)
IDENTITY_CHECK_RUN = 'python3 -I "$RUNNER_TEMP/signing-identity/signing-identity.py"'
ISOLATED_RELEASE_SCRIPTS = ("update-manifest.py",)
PYTHON_INTERPRETER = re.compile(r"\bpython3?((?:\s+-\w+)*)\s")
BARE_PATH_LINE = re.compile(r" *[\w./-]+ *")
CREDENTIAL_SHAPE = re.compile("|".join([
    r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
    r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    r"\bgh[pousr]_[A-Za-z0-9]{36,}",
    r"\bgithub_pat_[A-Za-z0-9_]{22,}",
    r"\bsk-(?:ant-|or-v1-|proj-)?[A-Za-z0-9_-]{32,}",
    r"\bAIza[0-9A-Za-z_-]{35}",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
]))
SECRET_NAMED_LITERAL = re.compile(
    r"(?i)(?:token|secret|password|passwd|credential|api[_-]?key|private[_-]?key|auth|bearer)"
    r"(?=[^\n\"'`]{0,40}[\"'`](?:[^\nA-Za-z0-9\"'`]{0,6}[\"'`])?([^\s\"'`]{16,})[\"'`])")
COMMAND_LINE_SECRET = re.compile(
    r"(?i)--(?:password|passwd|token|secret|api[-_]?key)[ =]+[^\s\"'<${}]{6,}")
CONTROL_CHARACTER = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]")

RUST_TOKEN = re.compile("|".join([r"//", r"/\*", r'\b[bc]?r(#*)"', r'"', r"'"]))
RUST_STRING = re.compile(r'"(?:\\.|[^"\\])*"?', re.S)
RUST_CHAR = re.compile(r"'(?:\\.[^'\n]*|[^'\\\n])'")
SCRIPT_TOKEN = re.compile("|".join([r"//", r"/\*", r"[\"'`/{}]"]))
SCRIPT_STRING = re.compile("|".join([r'"(?:\\.|[^"\\\n])*"?', r"'(?:\\.|[^'\\\n])*'?"]), re.S)
SCRIPT_REGEX = re.compile(r"/(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n\[])+/")
SCRIPT_REGEX_FOLLOWS = re.compile(r"(?:^|[(,=:\[!&|?{};+\-*%~^>])$|\b(?:return|typeof|case|do|else|in|of|new|delete|void|throw|yield|await)$")
TEMPLATE_TOKEN = re.compile(r"\\.|`|\$\{", re.S)
CSS_TOKEN = re.compile("|".join([r"/\*", r'"(?:\\.|[^"\\\n])*"?', r"'(?:\\.|[^'\\\n])*'?"]), re.S)
PYTHON_TOKEN = re.compile("|".join([
    r"#",
    r'"""(?:\\.|[^\\])*?(?:"""|\Z)',
    r"'''(?:\\.|[^\\])*?(?:'''|\Z)",
    r'"(?:\\.|[^"\\\n])*"?',
    r"'(?:\\.|[^'\\\n])*'?",
]), re.S)
SHELL_TOKEN = re.compile("|".join([
    r"(?:^|(?<=[\s;&|()]))#",
    r"\\.",
    r"'[^']*'?",
    r'"(?:\\.|[^"\\])*"?',
    r"(?<!<)<<-?[ \t]*([\"']?)([A-Za-z_]\w*)\1",
    r"\n",
]), re.M | re.S)


def line_end(source, index):
    end = source.find("\n", index)
    return len(source) if end == -1 else end


def block_end(source, index):
    end = source.find("*/", index + 2)
    return len(source) if end == -1 else end + 2


def rust_comments(source):
    spans, index = [], 0
    while match := RUST_TOKEN.search(source, index):
        start, token = match.start(), match.group()
        if token == "//":
            index = line_end(source, start)
            spans.append((start, index))
        elif token == "/*":
            index, depth = start + 2, 1
            while depth and index < len(source):
                if source.startswith("/*", index):
                    index, depth = index + 2, depth + 1
                elif source.startswith("*/", index):
                    index, depth = index + 2, depth - 1
                else:
                    index += 1
            spans.append((start, index))
        elif token == '"':
            index = RUST_STRING.match(source, start).end()
        elif token.endswith('"'):
            close = source.find('"' + match.group(1), match.end())
            index = len(source) if close == -1 else close + 1 + len(match.group(1))
        else:
            char = RUST_CHAR.match(source, start)
            index = char.end() if char else start + 1
    return spans


def script_comments(source):
    spans = []
    scan_script(source, 0, spans, False)
    return spans


def scan_script(source, index, spans, inside_template):
    depth = 0
    while match := SCRIPT_TOKEN.search(source, index):
        start, token = match.start(), match.group()
        index = start + 1
        if token == "//":
            index = line_end(source, start)
            spans.append((start, index))
        elif token == "/*":
            index = block_end(source, start)
            spans.append((start, index))
        elif token in "'\"":
            index = SCRIPT_STRING.match(source, start).end()
        elif token == "`":
            index = scan_template(source, index, spans)
        elif token == "/":
            regex = SCRIPT_REGEX.match(source, start)
            before = start
            while before and source[before - 1].isspace():
                before -= 1
            if regex and SCRIPT_REGEX_FOLLOWS.search(source, max(0, before - 12), before):
                index = regex.end()
        elif token == "{":
            depth += 1
        elif token == "}" and inside_template and depth == 0:
            return index
        elif token == "}":
            depth -= 1
    return len(source)


def scan_template(source, index, spans):
    while match := TEMPLATE_TOKEN.search(source, index):
        index = match.end()
        if match.group() == "`":
            return index
        if match.group() == "${":
            index = scan_script(source, index, spans, True)
    return len(source)


def css_comments(source):
    spans, index = [], 0
    while match := CSS_TOKEN.search(source, index):
        index = match.end()
        if match.group() == "/*":
            index = block_end(source, match.start())
            spans.append((match.start(), index))
    return spans


def python_comments(source):
    spans, index = [], 0
    while match := PYTHON_TOKEN.search(source, index):
        index = match.end()
        if match.group() == "#":
            index = line_end(source, match.start())
            spans.append((match.start(), index))
    return spans


def shell_comments(source):
    spans, heredocs, index = [], [], 0
    while match := SHELL_TOKEN.search(source, index):
        index = match.end()
        if match.group() == "#":
            index = line_end(source, match.start())
            spans.append((match.start(), index))
        elif match.group(2):
            heredocs.append(match.group(2))
        elif match.group() == "\n":
            for delimiter in heredocs:
                close = re.compile(rf"^[ \t]*{re.escape(delimiter)}[ \t]*$", re.M).search(source, index)
                index = len(source) if close is None else close.end()
            heredocs = []
    return spans


COMMENT_SCANNERS = {
    ".rs": rust_comments,
    ".ts": script_comments,
    ".tsx": script_comments,
    ".js": script_comments,
    ".mjs": script_comments,
    ".cjs": script_comments,
    ".py": python_comments,
    ".sh": shell_comments,
    ".css": css_comments,
}


def comment_lines(path, source):
    lines = set()
    for start, end in COMMENT_SCANNERS[Path(path).suffix](source):
        if source.startswith(TOOL_DIRECTIVES, start) or (start == 0 and source.startswith("#!")):
            continue
        first = source.count("\n", 0, start)
        for offset, text in enumerate(source[start:end].split("\n")):
            if text.strip():
                lines.add(first + offset)
    return len(lines)


@functools.cache
def tracked_files():
    try:
        listing = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True).stdout
    except FileNotFoundError as error:
        raise AssertionError("git is not on PATH, and the repository rules read the tracked files with git ls-files.") from error
    except subprocess.CalledProcessError as error:
        raise AssertionError(f"git ls-files failed ({error.stderr.decode('utf-8', 'replace').strip()}); run the repository rules inside a git checkout.") from error
    return tuple(name for name in listing.decode("utf-8").split("\0") if name)


@functools.cache
def tracked_text():
    texts = {}
    for path in tracked_files():
        data = (ROOT / path).read_bytes()
        if b"\0" not in data:
            texts[path] = data.decode("utf-8").replace("\r\n", "\n")
    return texts


def em_dashes(texts):
    return {path: text.count(EM_DASH) for path, text in texts.items()
            if EM_DASH in text and Path(path).name not in LOCK_FILES}


def control_characters(texts):
    counts = {path: len(CONTROL_CHARACTER.findall(text)) for path, text in texts.items()}
    return {path: count for path, count in counts.items() if count}


def credential_shapes(texts: dict[str, str]) -> dict[str, int]:
    counts = {path: len(CREDENTIAL_SHAPE.findall(text)) for path, text in texts.items()
              if Path(path).name not in LOCK_FILES}
    return {path: count for path, count in counts.items() if count}


def looks_random(literal: str) -> bool:
    shares = [literal.count(character) / len(literal) for character in set(literal)]
    entropy = -sum(share * math.log2(share) for share in shares)
    return (any(character.islower() for character in literal)
            and any(character.isupper() for character in literal)
            and any(character.isdigit() for character in literal)
            and entropy >= 3.5)


def secret_named_literals(texts: dict[str, str]) -> dict[str, int]:
    counts = {path: len({match.start(1) for match in SECRET_NAMED_LITERAL.finditer(text) if looks_random(match.group(1))})
              for path, text in texts.items() if Path(path).name not in LOCK_FILES}
    return {path: count for path, count in counts.items() if count}


def command_line_secrets(texts: dict[str, str]) -> dict[str, int]:
    counts = {path: len(COMMAND_LINE_SECRET.findall(text)) for path, text in texts.items()
              if Path(path).name not in LOCK_FILES}
    return {path: count for path, count in counts.items() if count}


def markdown_files(paths):
    return {path for path in paths if path.lower().endswith(".md")}


def engine_source(path):
    return re.match(r"crates/[^/]+/src/", path) is not None


def web_source(path):
    return path.startswith("apps/web/src/") and not path.endswith((".test.ts", ".test.tsx"))


def call_counts(texts, in_scope, pattern):
    counts = {path: len(pattern.findall(text)) for path, text in texts.items() if in_scope(path)}
    return {path: count for path, count in counts.items() if count}


def comment_counts(texts):
    counts = {path: comment_lines(path, text) for path, text in texts.items()
              if Path(path).suffix in COMMENT_SCANNERS}
    return {path: count for path, count in counts.items() if count}


def jobs_missing_test_packages(workflow: str) -> list[str]:
    jobs = WORKFLOW_JOB.findall(workflow.partition("\njobs:\n")[2] + "\n")
    return [name for name, body in jobs
            if any(script in body for script in SOURCE_CHECK_SCRIPTS)
            and not all(need in body for need in SOURCE_CHECK_NEEDS)]


def without_comments(text: str) -> str:
    return "".join(line for line in text.splitlines(keepends=True) if not line.lstrip().startswith("#"))


def holds_line(text: str, line: str) -> bool:
    return re.search(rf"^ *{re.escape(line)}$", text, re.M) is not None


def failing_unless(call: str) -> re.Pattern:
    return re.compile(rf"^ *if ! {re.escape(call)}; then\n(?: *echo [^\n]*\n)? *exit 1\n *fi$", re.M)


def unreachable_reasons(step: str, start: int, end: int, allowed_condition: str | None = None) -> list[str]:
    reasons = []
    condition = step_field(step, "if")
    if condition is not None and condition != allowed_condition:
        reasons.append(f"runs only if {condition}")
    if "continue-on-error" in step:
        reasons.append("continues on error")
    if re.search(r"\bexit 0\b|^ *exit *$", step[:start], re.M):
        reasons.append("comes after an exit 0")
    opened = {match.group(2) for match in HEREDOC_START.finditer(step[:start])}
    depth = 0
    for line in step[end:].splitlines():
        if line.strip() in opened:
            return reasons + ["sits inside a heredoc that ends after it"]
        for word in re.findall(r"\b(?:if|fi)\b", QUOTED_SHELL_TEXT.sub("", line)):
            depth += 1 if word == "if" else -1
            if depth < 0:
                return reasons + ["sits inside a block whose fi comes after it"]
    return reasons


def is_privileged(head: str, body: str) -> bool:
    return JOB_PRIVILEGE.search(head) is not None or JOB_SECRETS.search(body) is not None


def runs_identity_check_as_vetted(path: str, job: str, steps: str) -> bool:
    guard = IDENTITY_CHECK_GUARD.search(steps)
    runs = [line for line in steps.splitlines() if IDENTITY_CHECK_SCRIPT in line and "python" in line]
    return (path == RELEASE_WORKFLOW and job == MAC_SIGNING_JOB and guard is not None
            and holds_line(steps, IDENTITY_CHECK_BINDING) and bool(runs)
            and all(IDENTITY_CHECK_RUN in line for line in runs) and steps.find(IDENTITY_CHECK_RUN) > guard.end())


def unpassed_called_secrets(texts: dict[str, str]) -> list[str]:
    problems = []
    for path, text in texts.items():
        if not path.startswith(".github/workflows/"):
            continue
        for _, body in WORKFLOW_JOB.findall(text.partition("\njobs:\n")[2] + "\n"):
            call = LOCAL_WORKFLOW_CALL.search(body)
            if call is None:
                continue
            called = texts.get(call.group(1), "")
            declared = DECLARED_BLOCK.search(called)
            names = set(DECLARED_NAME.findall(declared.group(1))) if declared else set()
            passed = set(PASSED_BY_NAME.findall(body))
            for name in sorted(set(READ_BY_CALLED.findall(called)) - {"GITHUB_TOKEN"}):
                if name not in names:
                    problems.append(f"{call.group(1)}: reads secrets.{name} without declaring it under workflow_call")
                elif name not in passed:
                    problems.append(f"{path}: calls {call.group(1)} without passing secrets.{name} by name")
    return list(dict.fromkeys(problems))


def privileged_repository_code(texts: dict[str, str]) -> list[str]:
    called = sorted({match.group(1) for path, text in texts.items() if path.startswith(".github/workflows/")
                     for match in LOCAL_WORKFLOW_CALL.finditer(text)})
    workflows = list(dict.fromkeys([*RELEASE_WORKFLOWS, *called]))
    jobs = {path: WORKFLOW_JOB.findall(texts.get(path, "").partition("\njobs:\n")[2] + "\n") for path in workflows}
    called_with_privilege = {call.group(1) for path in workflows for _, body in jobs[path]
                             if (call := LOCAL_WORKFLOW_CALL.search(body.partition("    steps:\n")[0]))
                             and is_privileged(body.partition("    steps:\n")[0], body)}
    problems = []
    for path in workflows:
        for job, body in jobs[path]:
            head, _, steps = body.partition("    steps:\n")
            if is_privileged(head, body) or path in called_with_privilege:
                steps = without_comments(steps)
                found = dict.fromkeys(match.group() for match in REPOSITORY_CODE.finditer(steps))
                problems += [f"{path}: {job}: holds a write permission or a secret and runs repository code: {code}"
                             for code in found
                             if not (code == IDENTITY_CHECK_SCRIPT and runs_identity_check_as_vetted(path, job, steps))]
    return problems


def unisolated_release_script_runs(workflow: str) -> list[str]:
    runs = []
    for line in without_comments(workflow).splitlines():
        if not any(script in line for script in ISOLATED_RELEASE_SCRIPTS) or BARE_PATH_LINE.fullmatch(line):
            continue
        interpreter = PYTHON_INTERPRETER.search(line)
        if interpreter is None or "-I" not in interpreter.group(1).split():
            runs.append(line.strip())
    return runs


def step_field(step: str, field: str) -> str | None:
    match = re.search(rf"^(?:      - |        ){field}: (.+)$", step, re.M)
    return match.group(1) if match else None


def mac_release_problems(workflow: str) -> list[str]:
    problems = []
    for job, body in WORKFLOW_JOB.findall(workflow.partition("\njobs:\n")[2] + "\n"):
        head, _, step_text = body.partition("    steps:\n")
        steps = ["      - " + step for step in WORKFLOW_STEP.split(step_text)[1:]]
        is_decided = job != MAC_SIGNING_JOB
        for step in steps:
            label = step_field(step, "name") or step.partition("\n")[0].removeprefix("      - ")
            condition = step_field(step, "if")
            artifact = re.search(r"^          name: (\S+)$", step, re.M)
            if job == MAC_SIGNING_JOB and step_field(step, "id") == MAC_DECISION_STEP_ID:
                is_decided = True
            elif job == MAC_SIGNING_JOB and any(command in step for command in MAC_SIGNING_COMMANDS):
                if not is_decided:
                    problems.append(f"{job}: '{label}' signs or keeps a Mac file before the Mac decision")
                elif condition != MAC_SIGNED:
                    problems.append(f"{job}: '{label}' signs or keeps a Mac file without if: {MAC_SIGNED}")
            if (artifact and artifact.group(1) in MAC_ARTIFACTS and "actions/download-artifact@" in step
                    and condition != MAC_INCLUDED):
                problems.append(f"{job}: downloads {artifact.group(1)} without if: {MAC_INCLUDED}")
            if "continue-on-error" in step:
                problems.append(f"{job}: '{label}' continues on error")
            if "actions/upload-artifact@" in step and "if-no-files-found: error" not in step:
                problems.append(f"{job}: '{label}' keeps an artifact without if-no-files-found: error")
        needs = re.search(r"^    needs: \[?([^\]\n]*)\]?$", head, re.M)
        if needs and MAC_SIGNING_JOB in [need.strip() for need in needs.group(1).split(",")]:
            if f"needs.{MAC_SIGNING_JOB}.outputs." in head:
                problems.append(f"{job}: reads the outputs of {MAC_SIGNING_JOB} outside its steps")
            first = without_comments(steps[0]) if steps else ""
            check = MAC_DECISION_CHECK.search(first)
            if not (check and all(holds_line(first, binding) for binding in MAC_DECISION_BINDINGS)
                    and (holds_line(first, MAC_DECISION_PRERELEASE) or holds_line(without_comments(head), MAC_DECISION_PRERELEASE))):
                problems.append(f"{job}: needs {MAC_SIGNING_JOB} and does not check the Mac decision in its first step")
            else:
                problems += [f"{job}: the Mac decision check in its first step {reason}"
                             for reason in unreachable_reasons(first, check.start(), check.end())]
    return problems


def product_versions(texts: dict[str, str]) -> dict[str, str | None]:
    versions = {}
    for path, keys in PRODUCT_VERSION_FIELDS:
        node = tomllib.loads(texts[path]) if path.endswith(".toml") else json.loads(texts[path])
        for key in keys:
            node = node.get(key) if isinstance(node, dict) else None
        versions[f"{path}#/{'/'.join(keys)}"] = node
    return versions


def version_disagreements(versions: dict[str, str | None]) -> list[str]:
    if len(set(versions.values())) == 1 and None not in versions.values():
        return []
    return [f"{field} = {json.dumps(value)}" for field, value in versions.items()]


def unreleased_installer_objects(script: str) -> list[str]:
    return sorted({name for name in INSTALLER_OBJECT.findall(script)
                   if f"FinalReleaseComObject(${name})" not in script})


def shell_window_titles(sources: list[str]) -> list[str]:
    return ["Code Goblins"] + [f"Code Goblins | {reason}"
                               for source in sources for reason in SHELL_PROBLEM_REASON.findall(source)]


def title_waits_the_shell_never_meets(script: str, titles: list[str]) -> list[str]:
    return [pattern for pattern in WAITED_WINDOW_TITLE.findall(script)
            if not any(re.search(pattern, title) for title in titles)]


def desktop_smoke_title_problems(texts: dict[str, str]) -> list[str]:
    titles = shell_window_titles([texts[path] for path in UNIX_SHELL_REASON_SOURCES])
    problems = []
    for script in DESKTOP_SMOKE_SCRIPTS:
        if not WAITED_WINDOW_TITLE.search(texts[script]):
            problems.append(f"{script}: waits for no window title through capture_window '<pattern>', "
                            "so nothing ties the launch check to the titles the shell can show. Wait through capture_window.")
        problems += [
            f"{script}: waits for a window title matching {pattern}, which the shell on Linux and macOS never shows, "
            "so the launch check would time out. Match a title that apps/desktop/src-tauri/src/main.rs builds from the reasons in "
            + " and ".join(UNIX_SHELL_REASON_SOURCES) + "."
            for pattern in title_waits_the_shell_never_meets(texts[script], titles)]
    return problems


def early_exit_pipes(texts: dict[str, str]) -> list[str]:
    return [f"{path}: pipes into `{reader.strip()}` under pipefail. The reader leaves at its first match, so a command still "
            'printing fails now and then. Give the reader the whole output instead: grep -q pattern <<< "$(command)".'
            for path, text in texts.items() if path.endswith((".sh", ".yml")) and "pipefail" in text
            for reader in EARLY_EXIT_READER.findall(text)]


def plist_in(texts: dict[str, str], path: str) -> dict:
    return plistlib.loads(texts[path].encode("utf-8")) if path in texts else {}


def mac_microphone_problems(texts: dict[str, str]) -> list[str]:
    problems = []
    if plistlib.dumps(plist_in(texts, MAC_ENTITLEMENTS)) != plistlib.dumps(PINNED_MAC_ENTITLEMENTS):
        problems.append(f"{MAC_ENTITLEMENTS}: is not exactly {MICROPHONE_ENTITLEMENT} set to true, the pinned entitlements "
                        "of the Mac app. Change the pinned set only on purpose, in PINNED_MAC_ENTITLEMENTS, this file and "
                        f"the signing step of {RELEASE_WORKFLOW} together.")
    usage = plist_in(texts, MAC_INFO).get(MICROPHONE_USAGE)
    if not isinstance(usage, str) or not usage.strip():
        problems.append(f"{MAC_INFO}: carries no {MICROPHONE_USAGE}, so macOS refuses the app the microphone without asking.")
    release = texts.get(RELEASE_WORKFLOW, "")
    if "Entitlements.plist" in release:
        problems.append(f"{RELEASE_WORKFLOW}: names Entitlements.plist, so a job could take the entitlements from the "
                        "unprivileged build; the signing step writes its own pinned copy.")
    problems += [f'{RELEASE_WORKFLOW}: signs the Mac app without --entitlements "$entitlements", the pinned copy the '
                 f"signing step writes: {line.strip()}"
                 for line in HARDENED_APP_SIGNING.findall(release) if '--entitlements "$entitlements"' not in line]
    jobs = dict(WORKFLOW_JOB.findall(release.partition("\njobs:\n")[2] + "\n"))
    signing = [step for step in WORKFLOW_STEP.split(jobs.get(MAC_SIGNING_JOB, ""))[1:] if HARDENED_APP_SIGNING.search(step)]
    if len(signing) != 1:
        problems.append(f'{RELEASE_WORKFLOW}: {MAC_SIGNING_JOB} signs "$app" with the hardened runtime in {len(signing)} '
                        "steps, not one, so nothing ties the pinned entitlements to the app's signature.")
        return problems
    written = ["".join(line[len(indent):] for line in content.splitlines(keepends=True))
               for indent, content in PINNED_ENTITLEMENTS_WRITE.findall(signing[0])]
    if written != [texts.get(MAC_ENTITLEMENTS)]:
        problems.append(f"{RELEASE_WORKFLOW}: the signing step does not write its entitlements once, from text equal to "
                        f"{MAC_ENTITLEMENTS}, so the signed set and the tracked one can drift.")
    step = without_comments(signing[0])
    read_backs = {
        ENTITLEMENTS_READ_BACK: ENTITLEMENTS_READ_BACK_FUNCTION,
        **{call: failing_unless(call)
           for call in (f"entitled \"$app\" '{json.dumps(PINNED_MAC_ENTITLEMENTS)}'", "entitled \"$engine\" '{}'")},
    }
    found = {text: form.search(step) for text, form in read_backs.items()}
    problems += [f"{RELEASE_WORKFLOW}: the signing step does not read back exactly the pinned entitlements from the app "
                 f"and none from the engine, as live code that fails the step; it lacks: {text}"
                 for text, match in found.items() if match is None]
    definitions = len(ENTITLEMENTS_FUNCTION_START.findall(step))
    if definitions > 1:
        problems.append(f"{RELEASE_WORKFLOW}: the signing step defines entitled {definitions} times, so the read-back it "
                        "calls may not be the one the rule checks")
    if all(found.values()):
        problems += [f"{RELEASE_WORKFLOW}: the entitlement read-back {reason}"
                     for reason in unreachable_reasons(step, min(match.start() for match in found.values()),
                                                       max(match.end() for match in found.values()), MAC_SIGNED)]
    return problems


def ratchet_problems(rule, recorded, found, advice):
    problems = []
    for path in sorted(recorded.keys() | found.keys()):
        allowed, count = recorded.get(path, 0), found.get(path, 0)
        if count > allowed:
            problems.append(f"{path}: {rule} is recorded at {allowed} and found {count}. {advice}")
        elif count < allowed:
            problems.append(f"{path}: {rule} is recorded at {allowed} and found {count}. "
                            f"Lower its entry in scripts/repo-rules.json to {count}, deleting it at 0, so the record stays exact.")
    return problems


MAC_DECISION_RUN = (
    'case "$PRERELEASE/$SIGNER/$MAC" in',
    f"  {' | '.join(MAC_DECISIONS)}) ;;",
    "  *)",
    '    echo "::error::No release allows this Mac decision."',
    "    exit 1",
    "    ;;",
    "esac",
    'echo "MAC=$MAC" >> "$GITHUB_ENV"',
)


def mac_decision_step(run_lines, bindings=MAC_DECISION_BINDINGS, keys=""):
    return ("      - name: Check the Mac decision\n" + keys + "        env:\n"
            + "".join(f"          {binding}\n" for binding in bindings)
            + "        run: |\n" + "".join(f"          {line}\n" for line in run_lines))


class RepositoryRuleTests(unittest.TestCase):
    def assert_no_problems(self, problems):
        if problems:
            self.fail("\n" + "\n".join(problems))

    def test_em_dash_matching_skips_lock_files_and_other_dashes(self):
        texts = {"a.md": f"one {EM_DASH} two {EM_DASH}", "b.ts": "one - two \u2013 three", "x/Cargo.lock": EM_DASH}
        self.assertEqual(em_dashes(texts), {"a.md": 2})

    def test_no_tracked_text_file_contains_an_em_dash(self):
        self.assert_no_problems([
            f"{path}: em_dash allows 0 and found {count}. Replace each U+2014 with a plain hyphen, or write it as an escape in code."
            for path, count in sorted(em_dashes(tracked_text()).items())
        ])

    def test_control_character_matching(self):
        texts = {"a.mjs": "/^Loading\b/", "b.ts": "/^Loading\\b/ and\ttabs\r\nlines", "c.sh": "printf '\x1b[0m'"}
        self.assertEqual(control_characters(texts), {"a.mjs": 1, "c.sh": 1})

    def test_no_tracked_text_file_holds_a_control_character(self):
        self.assert_no_problems([
            f"{path}: holds {count} control characters, such as a backspace where a script meant to write the regex escape \\b. "
            "Write the escape sequence itself, so the pattern keeps its word boundary."
            for path, count in sorted(control_characters(tracked_text()).items())])

    def test_credential_shape_matching(self):
        token = ".".join(["eyJ" + "a" * 12, "b" * 12, "c" * 12])
        texts = {
            "token.rs": f'let signed = "{token}";',
            "cloud.py": "key = '" + "AKIA" + "A" * 16 + "'",
            "pieces.rs": 'let signed = ["eyJ' + "a" * 12 + '", "' + "b" * 12 + '"].join(".");',
            "style.css": ".task-state-needs_attention_from_the_owner_right_now {}",
            "x/package-lock.json": token,
        }
        self.assertEqual(credential_shapes(texts), {"token.rs": 1, "cloud.py": 1})

    def test_no_tracked_text_file_holds_a_credential_shaped_literal(self):
        self.assert_no_problems([
            f"{path}: holds text shaped like a credential, {count} times. Build a made-up test value at run time from pieces, "
            "so that no secret scanner reports it and a real one cannot hide among made-up ones."
            for path, count in sorted(credential_shapes(tracked_text()).items())])

    def test_secret_named_literal_matching(self):
        mixed = "".join(chr(ord("a") + index % 26) if index % 3 == 0 else chr(ord("A") + index % 26) if index % 3 == 1 else str(index % 10)
                        for index in range(16))
        texts = {
            "named.rs": f'let token = ["{mixed}", "{mixed}"].concat();',
            "plain.rs": f'let printed = "{mixed}";',
            "words.rs": 'const TOKEN: &str = "token-recognisable-3303";',
            "short.py": 'password = "Ab1"',
            "x/Cargo.lock": f'token = "{mixed}"',
            "snake.py": f'refresh_token = "{mixed}"',
            "pair.json": f'{{"bearer": "{mixed}"}}',
            "rows.mjs": f'expect(rows).toHaveText(["src/auth", "{mixed[:8]}.rs+{mixed[8:]}"]);',
            "twice.rs": f'let auth_token = "{mixed}";',
        }
        self.assertEqual(secret_named_literals(texts),
                         {"named.rs": 1, "snake.py": 1, "pair.json": 1, "rows.mjs": 1, "twice.rs": 1})

    def test_no_secret_named_variable_holds_a_random_looking_literal(self):
        self.assert_no_problems([
            f"{path}: a word such as token, secret, password, key or auth sits beside a random-looking literal, {count} times. "
            "The secret scanner reports that as a leaked secret. Build the value at run time and name the variable for its role in the test."
            for path, count in sorted(secret_named_literals(tracked_text()).items())])

    def test_command_line_secret_matching(self):
        value = "plain" + "value" + str(77)
        texts = {
            "flag.rs": f'"ran login --password {value} --verbose"',
            "equals.sh": f"tool --api-key={value}",
            "placeholder.md": "tool --token <your token>",
            "variable.sh": 'tool --password "$PASSWORD"',
            "built.rs": 'format!("ran login --password {value} --verbose")',
            "x/Cargo.lock": f"--secret {value}",
        }
        self.assertEqual(command_line_secrets(texts), {"flag.rs": 1, "equals.sh": 1})

    def test_no_tracked_text_file_passes_a_secret_on_a_command_line(self):
        self.assert_no_problems([
            f"{path}: a flag such as --password or --token is followed by a literal value, {count} times. "
            "The secret scanner reports that as a leaked secret. Build a made-up value at run time, or read a real one from the environment."
            for path, count in sorted(command_line_secrets(tracked_text()).items())])

    def test_markdown_matching_takes_only_markdown_paths(self):
        paths = ["docs/a.md", "NOTES.MD", "docs/a.mdx", "a.md.txt", "md/readme.txt"]
        self.assertEqual(markdown_files(paths), {"docs/a.md", "NOTES.MD"})

    def test_tracked_markdown_files_match_the_record(self):
        recorded, found = set(RECORD["markdown_files"]), markdown_files(tracked_files())
        self.assert_no_problems([
            f"{path}: markdown_files records {len(recorded)} files and git tracks {len(found)}, including this unrecorded one. "
            "New documents need the owner's request; with it, add the path to markdown_files in scripts/repo-rules.json."
            for path in sorted(found - recorded)
        ] + [
            f"{path}: markdown_files records {len(recorded)} files including this one, and git tracks {len(found)} without it. "
            "Remove it from markdown_files in scripts/repo-rules.json."
            for path in sorted(recorded - found)
        ])

    def test_process_creation_matching(self):
        texts = {
            "crates/core/src/a.rs": 'Command::new("git"); std::process::Command::new(x); tokio::process::Command::new(y)',
            "crates/core/src/b.rs": "MyCommand::new(x); Command::new_with(y); Command::new",
            "crates/core/tests/c.rs": 'Command::new("git")',
            "apps/desktop/src-tauri/src/d.rs": 'Command::new("git")',
        }
        self.assertEqual(call_counts(texts, engine_source, PROCESS_CREATION), {"crates/core/src/a.rs": 3})

    def test_process_creation_does_not_grow(self):
        found = call_counts(tracked_text(), engine_source, PROCESS_CREATION)
        self.assert_no_problems(ratchet_problems("process_creation", RECORD["process_creation"], found,
            "Engine code must not start new processes; reuse an existing launch path, or raise the record only with the owner's approval."))

    def test_engine_sleep_matching(self):
        texts = {
            "crates/core/src/a.rs": "std::thread::sleep(d); tokio::time::sleep(d).await; thread::sleep(d)",
            "crates/core/src/b.rs": "runtime::sleep(d); thread::sleep_ms(d); sleep(d)",
            "crates/core/tests/c.rs": "thread::sleep(d)",
        }
        self.assertEqual(call_counts(texts, engine_source, ENGINE_SLEEP), {"crates/core/src/a.rs": 3})

    def test_engine_sleep_does_not_grow(self):
        found = call_counts(tracked_text(), engine_source, ENGINE_SLEEP)
        self.assert_no_problems(ratchet_problems("engine_sleep", RECORD["engine_sleep"], found,
            "Engine code must not add sleeps; wait on an event, channel or deadline instead, or raise the record only with the owner's approval."))

    def test_web_timer_matching(self):
        texts = {
            "apps/web/src/a.ts": "setTimeout(f, 1); window.setInterval(f, 2)",
            "apps/web/src/b.tsx": "resetTimeout(f); clearTimeout(t); setTimeoutLater(f)",
            "apps/web/src/c.test.ts": "setTimeout(f, 1)",
            "apps/web/src/d.test.tsx": "setInterval(f, 1)",
            "apps/web/tests/e.mjs": "setTimeout(f, 1)",
        }
        self.assertEqual(call_counts(texts, web_source, WEB_TIMER), {"apps/web/src/a.ts": 2})

    def test_web_timers_do_not_grow(self):
        found = call_counts(tracked_text(), web_source, WEB_TIMER)
        self.assert_no_problems(ratchet_problems("web_timers", RECORD["web_timers"], found,
            "The web app must not add timers; react to state or events instead, or raise the record only with the owner's approval."))

    def test_scripted_window_matching(self):
        texts = {
            "apps/web/src/a.ts": 'window.open(url); window.open ("x"); window.opener; open("connections")',
            "apps/web/src/b.tsx": "dialog.open(); popup.window.opened(); reopen(window)",
            "apps/web/src/c.test.ts": "window.open(url)",
        }
        self.assertEqual(call_counts(texts, web_source, SCRIPTED_WINDOW), {"apps/web/src/a.ts": 1})

    def test_the_web_app_opens_no_window_from_script(self):
        self.assert_no_problems([
            f"{path}: calls window.open {count} times. WebView2 hands the desktop shell a new-window request for it "
            "without any press, and the shell opens such a request in the system browser. Use a link the owner presses."
            for path, count in sorted(call_counts(tracked_text(), web_source, SCRIPTED_WINDOW).items())])

    def test_comment_scanners_skip_literals_and_count_real_comments(self):
        cases = [
            ("a.rs", 'let url = "https://example.com";\nlet x = 1; // real', 1),
            ("a.rs", 'let raw = r#"// not "quoted" /* not */"#; let quote = \'"\'; let slash = \'/\';', 0),
            ("a.rs", "fn f<'a>(x: &'a str) -> &'a str { x } // real", 1),
            ("a.rs", "/* outer /* inner */\nstill\n*/ let x = 1;\n/// doc\n//! inner doc", 5),
            ("a.rs", "// SAFETY: no arguments.\nunsafe { f() }", 0),
            ("a.ts", "const url = 'https://example.com'; const hex = \"#fff\";", 0),
            ("a.ts", "const t = `// not ${value} /* not */`;\nconst u = `${value /* real */}`;", 1),
            ("a.ts", "const re = /\\/*[\"'`]/g;\nconst half = total / 2; /* real */", 1),
            ("a.ts", "/** doc\n * more\n */\nexport const a = 1;", 3),
            ("a.d.ts", '/// <reference types="vite/client" />', 0),
            ("a.tsx", 'const a = <div className="p-2">{/* real */}</div>;', 1),
            ("a.css", "a { background: url('//cdn/x.png'); content: \"/* not */\"; }\nb { color: red; } /* real */", 1),
            ("a.py", "#!/usr/bin/env python3\nhex = '#fff'\nx = 1  # real", 1),
            ("a.py", 's = """\n# not\n"""\nt = "#" + \'#\'', 0),
            ("a.sh", "#!/bin/sh\necho \"#not\" '#not' $# ${#x} ${x#y} a#b\nls # real", 1),
            ("a.sh", "cat <<'EOF' > out\n# not\nEOF\n# real", 1),
        ]
        for path, source, expected in cases:
            with self.subTest(path=path, source=source):
                self.assertEqual(comment_lines(path, source), expected)

    def test_code_comments_do_not_grow(self):
        self.assert_no_problems(ratchet_problems("comment_lines", RECORD["comment_lines"], comment_counts(tracked_text()),
            "Do not add comments to code; express the constraint as a name, a type, a test or a static rule, or raise the record only with the owner's approval."))

    def test_source_check_job_matching(self):
        install = "      - run: sudo apt-get install -y " + " ".join(SOURCE_CHECK_NEEDS) + "\n"
        check = "      - run: sh scripts/check.sh\n"
        package = "      - run: sh scripts/package-dev.sh /out\n"
        workflow = ("on:\n  push:\n    paths: ['scripts/check.sh']\njobs:\n"
                    "  ready:\n    steps:\n" + install + "\n" + check
                    + "  bare:\n    steps:\n" + check
                    + "  short:\n    steps:\n" + install.replace(" gnome-keyring", "") + package
                    + "  unsandboxed:\n    steps:\n" + install.replace(" bubblewrap", "") + check
                    + "  other:\n    steps:\n      - run: cargo build\n")
        self.assertEqual(jobs_missing_test_packages(workflow), ["bare", "short", "unsandboxed"])

    def test_every_job_that_runs_the_source_checks_installs_their_packages(self):
        self.assert_no_problems([
            f"{path}: the job {job} runs the source checks without {' '.join(SOURCE_CHECK_NEEDS)}, "
            "which the keyring and sandbox tests need. Add the install step and the namespace setting before the checks."
            for path, text in sorted(tracked_text().items()) if path.startswith(".github/workflows/")
            for job in jobs_missing_test_packages(text)])

    def test_mac_release_rule_matching(self):
        def artifact(action, name, condition=None, extra=""):
            return (f"      - uses: actions/{action}-artifact@pinned\n"
                    + (f"        if: {condition}\n" if condition else "")
                    + f"        with:\n          name: {name}\n" + extra)

        check = mac_decision_step(MAC_DECISION_RUN)
        workflow = (
            "on: push\njobs:\n"
            "  macos-sign:\n    steps:\n"
            "      - name: Too early\n        run: codesign --sign x app\n"
            "      - name: Decide\n        id: keychain\n        run: security import c -T /usr/bin/codesign\n"
            f"      - name: Sign\n        if: {MAC_SIGNED}\n        run: codesign --sign x app\n"
            "      - name: Notarise\n        run: xcrun notarytool submit app\n"
            + artifact("upload", "macos-update", MAC_SIGNED, "          if-no-files-found: error\n")
            + f"  checked:\n    needs: [gate, macos-sign]\n    env:\n      {MAC_DECISION_PRERELEASE}\n    steps:\n" + check
            + artifact("download", "macos-update", MAC_INCLUDED)
            + "  unchecked:\n    needs: macos-sign\n    env:\n      MAC: ${{ needs.macos-sign.outputs.mac }}\n    steps:\n"
            + artifact("download", "macos-disk-image", "needs.gate.outputs.prerelease == 'true'", "        continue-on-error: true\n")
            + artifact("upload", "release", None, "          if-no-files-found: warn\n")
            + "  other:\n    needs: gate\n    steps:\n" + artifact("download", "macos-update"))

        self.assertEqual(mac_release_problems(workflow), [
            "macos-sign: 'Too early' signs or keeps a Mac file before the Mac decision",
            f"macos-sign: 'Notarise' signs or keeps a Mac file without if: {MAC_SIGNED}",
            f"unchecked: downloads macos-disk-image without if: {MAC_INCLUDED}",
            "unchecked: 'uses: actions/download-artifact@pinned' continues on error",
            "unchecked: 'uses: actions/upload-artifact@pinned' keeps an artifact without if-no-files-found: error",
            "unchecked: reads the outputs of macos-sign outside its steps",
            "unchecked: needs macos-sign and does not check the Mac decision in its first step",
            f"other: downloads macos-update without if: {MAC_INCLUDED}",
        ])

    def test_mac_decision_check_counts_only_live_code_that_fails_the_step(self):
        cases = {
            "live": (mac_decision_step(MAC_DECISION_RUN), True),
            "commented out": (mac_decision_step([f"# {line}" for line in MAC_DECISION_RUN]), False),
            "a binding commented out": (
                mac_decision_step(MAC_DECISION_RUN, (f"# {MAC_DECISION_BINDINGS[0]}", MAC_DECISION_BINDINGS[1])), False),
            "a default branch that does not exit": (
                mac_decision_step([line for line in MAC_DECISION_RUN if line.strip() != "exit 1"]), False),
            "the check behind a comment sign": (mac_decision_step([f"true # {line}" for line in MAC_DECISION_RUN]), False),
            "a step that continues on error": (mac_decision_step(MAC_DECISION_RUN, keys="        continue-on-error: true\n"), False),
            "a step condition": (mac_decision_step(MAC_DECISION_RUN, keys=f"        if: {MAC_INCLUDED}\n"), False),
            "an exit 0 before the check": (mac_decision_step(["exit 0", *MAC_DECISION_RUN]), False),
            "the check inside a heredoc": (mac_decision_step(["cat > /dev/null <<'SKIP'", *MAC_DECISION_RUN, "SKIP"]), False),
            "the check inside if false": (mac_decision_step(["if false; then", *MAC_DECISION_RUN, "fi"]), False),
        }
        for label, (step, is_accepted) in cases.items():
            with self.subTest(label):
                workflow = ("on: push\njobs:\n  reader:\n    needs: [gate, macos-sign]\n"
                            f"    env:\n      {MAC_DECISION_PRERELEASE}\n    steps:\n" + step)

                problems = mac_release_problems(workflow)

                self.assertEqual(problems == [], is_accepted, problems)

    def test_the_release_takes_mac_files_only_by_the_checked_mac_decision(self):
        self.assert_no_problems([
            f"{RELEASE_WORKFLOW}: {problem}. The keychain step of {MAC_SIGNING_JOB} decides once whether the Mac is in "
            "the release: nothing is signed before it or without its 'included', every job that needs it checks the "
            "decision in its first step, Mac artifacts are fetched only when it says 'included', and no step may "
            "pass over a missing file."
            for problem in mac_release_problems(tracked_text()[RELEASE_WORKFLOW])])

    def test_product_version_matching(self):
        texts = {
            "Cargo.toml": '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "2.0.0-1"\n',
            "apps/desktop/src-tauri/Cargo.toml": '[package]\nname = "d"\nversion = "2.0.0-1"\n\n[dependencies]\ntauri = { version = "2" }\n',
            "apps/desktop/src-tauri/tauri.conf.json": '{"version": "2.0.0-1", "plugins": {"version": "9"}}',
            "apps/web/package.json": '{"version": "2.0.0-1", "dependencies": {"react": "19.0.0"}}',
            "apps/web/package-lock.json": '{"version": "2.0.0-1", "packages": {"": {"version": "2.0.0-1"}, "node_modules/react": {"version": "19.0.0"}}}',
        }
        self.assertEqual(version_disagreements(product_versions(texts)), [])
        drifted = dict(texts, **{"apps/web/package.json": '{"version": "2.0.0"}',
                                 "apps/web/package-lock.json": '{"version": "2.0.0-1", "packages": {"": {}}}'})
        self.assertEqual(version_disagreements(product_versions(drifted)), [
            'Cargo.toml#/workspace/package/version = "2.0.0-1"',
            'apps/desktop/src-tauri/Cargo.toml#/package/version = "2.0.0-1"',
            'apps/desktop/src-tauri/tauri.conf.json#/version = "2.0.0-1"',
            'apps/web/package.json#/version = "2.0.0"',
            'apps/web/package-lock.json#/version = "2.0.0-1"',
            'apps/web/package-lock.json#/packages//version = null',
        ])

    def test_product_version_fields_agree(self):
        self.assert_no_problems([
            f"{field}, and every product version field must hold the same release version. "
            "Set them together, and regenerate the lock files with cargo and npm."
            for field in version_disagreements(product_versions(tracked_text()))])

    def test_installer_object_release_matching(self):
        script = ("$view = Invoke-ComMethod $database 'OpenView' @('SELECT 1')\n"
                  "$names = Get-ComProperty $view 'ColumnInfo' @(0)\n"
                  "while ($null -ne ($record = Invoke-ComMethod $view 'Fetch' @())) { }\n"
                  "[void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)\n")
        self.assertEqual(unreleased_installer_objects(script), ["names", "record"])
        self.assertEqual(unreleased_installer_objects("$summary = Get-ComProperty $database 'SummaryInformation' @(0)"), [])

    def test_workflows_release_every_installer_object_they_fetch(self):
        self.assert_no_problems([
            f"{path}: ${name} is fetched from the installer database and never released. An unreleased record keeps its row's "
            "stream open, so a later export of that table writes no stream file, depending on when garbage is collected. "
            "Release it with FinalReleaseComObject as soon as it has been read."
            for path, text in sorted(tracked_text().items()) if path.startswith(".github/workflows/")
            for name in unreleased_installer_objects(text)])

    def test_desktop_file_actions_ignore_terminal_editor_overrides(self):
        actions = (ROOT / "apps/desktop/src-tauri/src/project_file.rs").read_text(encoding="utf-8")
        self.assertNotRegex(actions, r'"(?:VISUAL|EDITOR)"')

    def test_window_title_wait_matching(self):
        status = 'Self::new(\n            "engine-exited",\n            "The engine stopped while it was starting",\n        )'
        unix = 'Problem::new("herdr-missing", "Herdr Core 0.1.23 is not installed")'
        titles = shell_window_titles([status, unix])
        self.assertEqual(titles, ["Code Goblins",
                                  "Code Goblins | The engine stopped while it was starting",
                                  "Code Goblins | Herdr Core 0.1.23 is not installed"])
        script = ("capture_window '^Code Goblins \\| Herdr Core [0-9.]+ is not installed$' \"$SCREENSHOT\"\n"
                  "capture_window '^(Code Goblins|Goblins . Home)$' \"$CONNECTED\"\n"
                  "capture_window '^Code Goblins.*[Dd]isconnected' \"$SCREENSHOT\"\n")
        self.assertEqual(title_waits_the_shell_never_meets(script, titles), ["^Code Goblins.*[Dd]isconnected"])
        self.assertEqual(title_waits_the_shell_never_meets("", titles), [])

    def test_title_rule_reads_every_desktop_launch_check(self):
        sources = {UNIX_SHELL_REASON_SOURCES[0]: 'Self::new("engine-exited", "The engine stopped while it was starting")',
                   UNIX_SHELL_REASON_SOURCES[1]: 'Problem::new("herdr-missing", "Herdr Core 0.1.23 is not installed")'}
        shown = "capture_window '^Code Goblins \\| Herdr Core [0-9.]+ is not installed$' \"$SCREENSHOT\"\n"
        unshown = "capture_window '^Code Goblins \\| Herdr is missing$' \"$SCREENSHOT\"\n"
        for script in DESKTOP_SMOKE_SCRIPTS:
            with self.subTest(script=script):
                texts = {**sources, **{path: shown for path in DESKTOP_SMOKE_SCRIPTS}}
                self.assertEqual(desktop_smoke_title_problems(texts), [])
                texts[script] = unshown
                self.assertEqual([problem.partition(" which ")[0] for problem in desktop_smoke_title_problems(texts)],
                                 [f"{script}: waits for a window title matching ^Code Goblins \\| Herdr is missing$,"])
                texts[script] = "launch_shell\n"
                self.assertEqual([problem.partition(":")[0] for problem in desktop_smoke_title_problems(texts)], [script])

    def test_the_desktop_launch_checks_wait_only_for_titles_the_shell_shows(self):
        self.assert_no_problems(desktop_smoke_title_problems(tracked_text()))

    def test_early_exit_pipe_matching(self):
        def problems(line, path="scripts/smoke.sh", head="set -euo pipefail\n"):
            return early_exit_pipes({path: f"{head}{line}\n"})

        for line in ("status | grep -q ready", "status | grep -i -q ready", "status |grep -qx ready", "status | grep -m1 ready",
                     "status | grep --quiet ready", "status | head -1", "status \\\n  | grep -q ready"):
            with self.subTest(line=line):
                self.assertEqual(len(problems(line)), 1)
        self.assertEqual(len(problems("status | grep -q ready", path=".github/workflows/check.yml")), 1)
        for line in ('grep -q ready <<< "$(status)"', "status | grep ready", "test -f log || grep -q ready log", "status | cut -d' ' -f1"):
            with self.subTest(line=line):
                self.assertEqual(problems(line), [])
        self.assertEqual(problems("status | grep -q ready", head=""), [])
        self.assertEqual(problems("status | grep -q ready", path="docs/notes.md"), [])

    def test_no_script_pipes_a_command_into_a_reader_that_leaves_early(self):
        self.assert_no_problems(early_exit_pipes(tracked_text()))

    def test_privileged_repository_code_matching(self):
        def job(name, head, steps):
            return f"  {name}:\n{head}    steps:\n" + "".join(f"      - {step}\n" for step in steps)

        def release(*jobs, **called):
            return {RELEASE_WORKFLOW: "on: push\njobs:\n" + "".join(jobs),
                    **{f".github/workflows/{name}.yml": "on: workflow_call\njobs:\n" + text for name, text in called.items()}}

        write = "    permissions:\n      contents: write\n"
        protected = "    environment: release\n"
        hash_check = (f"env:\n          {IDENTITY_CHECK_BINDING}\n        run: |\n"
                      "          actual=\"$(shasum -a 256 signing-identity.py | cut -d ' ' -f 1)\"\n"
                      '          if [[ "$actual" != "$IDENTITY_CHECK_SHA256" ]]; then\n            exit 1\n          fi')
        identity_run = f"run: {IDENTITY_CHECK_RUN} --identity x"
        checkout_job = job("sign", "", ["uses: actions/checkout@pinned"])
        cases = {
            "a checkout under a block write permission": (release(job("a", write, ["uses: actions/checkout@pinned"])), "actions/checkout@"),
            "a tool with no extension under a flow write permission": (
                release(job("a", "    permissions: { contents: write }\n", ["run: ./tool --go"])), "./tool"),
            "a clone beside a secret by index": (
                release(job("a", "", ["env:\n          KEY: ${{ secrets['KEY'] }}\n        run: git clone https://example.com/x"])), "git clone"),
            "a clone beside every secret": (
                release(job("a", "", ["env:\n          ALL: ${{ toJSON(secrets) }}\n        run: gh repo clone owner/x"])), "gh repo clone"),
            "a download piped to a shell": (release(job("a", protected, ["run: curl -fsSL https://example.com/i | sh"])), "| sh"),
            "a download run by python": (release(job("a", protected, ['run: python3 -c "$(curl -fsSL https://example.com/x)"'])), "$(curl"),
            "a download fed to bash": (release(job("a", protected, ["run: bash <(curl -s https://example.com/x)"])), "bash <("),
            "a quoted local action": (release(job("a", protected, ['uses: "./tools/approve"'])), 'uses: "./'),
            "a local action after two spaces": (release(job("a", protected, ["uses:  ./tools/approve"])), "uses:  ./"),
            "a privileged caller of a workflow that checks out": (
                release("  caller:\n    permissions:\n      id-token: write\n    uses: './.github/workflows/called.yml'\n",
                        called=checkout_job), "called.yml: sign"),
            "a caller passing every secret to a workflow that runs a script": (
                release("  caller:\n    uses: ./.github/workflows/called.yml\n    secrets: inherit\n",
                        called=job("sign", "", ["run: python3 -I scripts/x.py"])), "called.yml: sign"),
            "a reading caller of a workflow that checks out": (
                release("  caller:\n    permissions:\n      contents: read\n    uses: ./.github/workflows/called.yml\n",
                        called=checkout_job), None),
            "a reader that checks out": (release(job("a", "    permissions:\n      contents: read\n",
                                                     ["uses: actions/checkout@pinned", "run: python3 scripts/check.py"])), None),
            "a script named only in a comment": (release(job("a", write, ["run: |\n          # python3 scripts/check.py\n          true"])), None),
            "the vetted identity check": (release(job(MAC_SIGNING_JOB, protected, [hash_check, identity_run])), None),
            "the identity check without -I": (
                release(job(MAC_SIGNING_JOB, protected, [hash_check, identity_run.replace(" -I", "")])), IDENTITY_CHECK_SCRIPT),
            "the identity check without its hash check": (release(job(MAC_SIGNING_JOB, protected, [identity_run])), IDENTITY_CHECK_SCRIPT),
            "the identity check before its hash check": (
                release(job(MAC_SIGNING_JOB, protected, [identity_run, hash_check])), IDENTITY_CHECK_SCRIPT),
            "the identity check in another job": (release(job("other-sign", protected, [hash_check, identity_run])), IDENTITY_CHECK_SCRIPT),
        }
        for label, (texts, refused) in cases.items():
            with self.subTest(label):
                problems = privileged_repository_code(texts)

                if refused is None:
                    self.assertEqual(problems, [])
                else:
                    self.assertTrue(any(refused in problem for problem in problems), problems)

    def test_called_secret_matching(self):
        def called(declared, read):
            secrets = "".join(f"      {name}:\n        required: false\n" for name in declared)
            head = "on:\n  workflow_call:\n    inputs:\n      file:\n        type: string\n"
            return (head + ("    secrets:\n" + secrets if declared else "") + "jobs:\n  sign:\n    environment: release\n"
                    "    steps:\n" + "".join(f"      - run: sign --id ${{{{ secrets.{name} }}}}\n" for name in read))

        def caller(passed):
            lines = "".join(f"      {name}: ${{{{ secrets.{name} }}}}\n" for name in passed)
            return ("on: push\njobs:\n  sign:\n    uses: ./.github/workflows/called.yml\n"
                    + ("    secrets:\n" + lines if passed else ""))

        cases = {
            "a secret read, declared and passed": (["KEY"], ["KEY"], ["KEY"], None),
            "a secret read and declared but not passed": (["KEY"], ["KEY"], [], "without passing secrets.KEY"),
            "a secret read but not declared": ([], ["KEY"], ["KEY"], "without declaring it"),
            "one of two secrets not passed": (["KEY", "OTHER"], ["KEY", "OTHER"], ["KEY"], "without passing secrets.OTHER"),
            "the run token needs no passing": ([], ["GITHUB_TOKEN"], [], None),
            "a called workflow that reads no secret": ([], [], [], None),
        }
        for label, (declared, read, passed, refused) in cases.items():
            with self.subTest(label):
                problems = unpassed_called_secrets({".github/workflows/release.yml": caller(passed),
                                                    ".github/workflows/called.yml": called(declared, read)})

                if refused is None:
                    self.assertEqual(problems, [])
                else:
                    self.assertTrue(any(refused in problem for problem in problems), problems)

    def test_every_secret_a_called_workflow_reads_is_passed_by_name(self):
        self.assert_no_problems([
            f"{problem}. GitHub hands an environment secret to a called workflow only when its caller passes it by name, "
            "and one that is not passed reads as empty with no error."
            for problem in unpassed_called_secrets(tracked_text())])

    def test_no_job_with_a_write_permission_or_a_secret_runs_repository_code(self):
        self.assert_no_problems([
            f"{problem}. A job that can publish, sign or read a secret, or a workflow such a job calls, runs only workflow "
            "text and pinned tools; run repository scripts in a job with read access alone and hand its result over with "
            f"a SHA-256. The one exception is the Mac identity check in {MAC_SIGNING_JOB}, run with python3 -I after the "
            "SHA-256 the gate handed over is checked."
            for problem in privileged_repository_code(tracked_text())])

    def test_unisolated_release_script_matching(self):
        isolated = ["python3 -I scripts/update-manifest.py check --folder release",
                    "python -I -B scripts/update-manifest.py check",
                    "  scripts/update-manifest.py",
                    "# python3 scripts/update-manifest.py write",
                    "python3 scripts/production-preflight.py --require-complete"]
        unisolated = ["python3 scripts/update-manifest.py write --folder bundles",
                      "- run: python3 scripts/update-manifest.py write",
                      "sudo python3 scripts/update-manifest.py write",
                      "python3 ./scripts/update-manifest.py write",
                      'python3 "scripts/update-manifest.py" write',
                      "cd scripts && python3 update-manifest.py write",
                      "./scripts/update-manifest.py write",
                      "python3 -B scripts/update-manifest.py write"]

        runs = unisolated_release_script_runs("".join(f"          {line}\n" for line in isolated + unisolated))

        self.assertEqual(runs, unisolated)

    def test_release_scripts_run_isolated_from_the_environment(self):
        self.assert_no_problems([
            f"{RELEASE_WORKFLOW}: runs {run} without -I, so PYTHONPATH, user site packages or a module beside the script "
            "could change what checks the release files. Run it as python3 -I."
            for run in unisolated_release_script_runs(tracked_text()[RELEASE_WORKFLOW])])

    def test_mac_microphone_matching(self):
        pinned = plistlib.dumps(PINNED_MAC_ENTITLEMENTS).decode()
        loose = plistlib.dumps({**PINNED_MAC_ENTITLEMENTS, "com.apple.security.cs.disable-library-validation": True}).decode()

        def refusing(call):
            return [f"if ! {call}; then", '  echo "::error::not the pinned entitlements"', "  exit 1", "fi"]

        app_call = f"entitled \"$app\" '{json.dumps(PINNED_MAC_ENTITLEMENTS)}'"
        engine_call = "entitled \"$engine\" '{}'"
        function = ["entitled() {", f"  {ENTITLEMENTS_READ_BACK}", "}"]

        def workflow(entitlements=pinned, read_back_function=function, app_entitlements='--entitlements "$entitlements" ',
                     app_read_back=refusing(app_call), engine_read_back=refusing(engine_call), packed="", keys="",
                     before=(), after=()):
            lines = ['entitlements="$(mktemp -d)/pinned-entitlements.plist"', "cat > \"$entitlements\" <<'EOF'",
                     *entitlements.splitlines(), "EOF", *before, *read_back_function,
                     'codesign --force --options runtime --sign "$SIGNING_HASH" "$engine"',
                     f'codesign --force --options runtime {app_entitlements}--sign "$SIGNING_HASH" "$app"',
                     *app_read_back, *engine_read_back, *after]
            return ("on: push\njobs:\n  macos-build:\n    steps:\n      - run: tar -cf app.tar app" + packed + "\n"
                    f"  macos-sign:\n    steps:\n      - name: Sign\n        if: {MAC_SIGNED}\n" + keys + "        run: |\n"
                    + "".join(f"          {line}\n" for line in lines))

        good = {
            MAC_ENTITLEMENTS: pinned,
            MAC_INFO: plistlib.dumps({MICROPHONE_USAGE: "Code Goblins uses the microphone when you dictate."}).decode(),
            RELEASE_WORKFLOW: workflow(),
        }
        self.assertEqual(mac_microphone_problems(good), [])
        cases = {
            "an extra entitlement in the tracked file": ({MAC_ENTITLEMENTS: loose}, [MAC_ENTITLEMENTS, RELEASE_WORKFLOW]),
            "an extra entitlement in both copies": (
                {MAC_ENTITLEMENTS: loose, RELEASE_WORKFLOW: workflow(entitlements=loose)}, [MAC_ENTITLEMENTS]),
            "an extra entitlement in the signing step": ({RELEASE_WORKFLOW: workflow(entitlements=loose)}, [RELEASE_WORKFLOW]),
            "the microphone as a number": (
                {MAC_ENTITLEMENTS: plistlib.dumps({MICROPHONE_ENTITLEMENT: 1}).decode()}, [MAC_ENTITLEMENTS, RELEASE_WORKFLOW]),
            "the microphone set to false": (
                {MAC_ENTITLEMENTS: plistlib.dumps({MICROPHONE_ENTITLEMENT: False}).decode()}, [MAC_ENTITLEMENTS, RELEASE_WORKFLOW]),
            "a blank usage string": ({MAC_INFO: plistlib.dumps({MICROPHONE_USAGE: " "}).decode()}, [MAC_INFO]),
            "no usage string": ({MAC_INFO: plistlib.dumps({}).decode()}, [MAC_INFO]),
            "the build packing the tracked file": ({RELEASE_WORKFLOW: workflow(packed=" Entitlements.plist")}, [RELEASE_WORKFLOW]),
            "the app signed without the pinned copy": ({RELEASE_WORKFLOW: workflow(app_entitlements="")}, [RELEASE_WORKFLOW]),
            "a read-back that only looks for the key": (
                {RELEASE_WORKFLOW: workflow(read_back_function=[
                    "entitled() {", f"  codesign --display --entitlements - --xml \"$1\" | grep -q {MICROPHONE_ENTITLEMENT}", "}"])},
                [RELEASE_WORKFLOW]),
            "the read-back function commented out": (
                {RELEASE_WORKFLOW: workflow(read_back_function=[f"# {line}" for line in function])}, [RELEASE_WORKFLOW]),
            "no read-back of the app": (
                {RELEASE_WORKFLOW: workflow(app_read_back=refusing(f"true {MICROPHONE_ENTITLEMENT}"))}, [RELEASE_WORKFLOW]),
            "the app read-back commented out": (
                {RELEASE_WORKFLOW: workflow(app_read_back=[f"# {line}" for line in refusing(app_call)])}, [RELEASE_WORKFLOW]),
            "an app read-back that does not fail the step": (
                {RELEASE_WORKFLOW: workflow(app_read_back=[line for line in refusing(app_call) if line.strip() != "exit 1"])},
                [RELEASE_WORKFLOW]),
            "no read-back of the engine": ({RELEASE_WORKFLOW: workflow(engine_read_back=refusing("true"))}, [RELEASE_WORKFLOW]),
            "the engine read-back behind a comment sign": (
                {RELEASE_WORKFLOW: workflow(engine_read_back=[f"true # {line}" for line in refusing(engine_call)])},
                [RELEASE_WORKFLOW]),
            "a signing step that continues on error": (
                {RELEASE_WORKFLOW: workflow(keys="        continue-on-error: true\n")}, [RELEASE_WORKFLOW]),
            "another signing step condition": (
                {RELEASE_WORKFLOW: workflow().replace(f"if: {MAC_SIGNED}", "if: always()")}, [RELEASE_WORKFLOW]),
            "an exit 0 before the read-back": ({RELEASE_WORKFLOW: workflow(before=["exit 0"])}, [RELEASE_WORKFLOW]),
            "the read-back inside a heredoc": (
                {RELEASE_WORKFLOW: workflow(before=["cat > /dev/null <<'SKIP'"], after=["SKIP"])}, [RELEASE_WORKFLOW]),
            "the read-back inside if false": (
                {RELEASE_WORKFLOW: workflow(before=["if false; then"], after=["fi"])}, [RELEASE_WORKFLOW]),
            "a second definition of entitled": (
                {RELEASE_WORKFLOW: workflow(read_back_function=[*function, "entitled() {", "  true", "}"])}, [RELEASE_WORKFLOW]),
            "no hardened signing of the app": ({RELEASE_WORKFLOW: "on: push\njobs:\n"}, [RELEASE_WORKFLOW]),
        }
        for label, (broken, paths) in cases.items():
            with self.subTest(label):
                problems = mac_microphone_problems({**good, **broken})
                self.assertEqual([problem.partition(":")[0] for problem in problems], paths, problems)
        self.assertEqual([problem.partition(":")[0] for problem in mac_microphone_problems({RELEASE_WORKFLOW: workflow()})],
                         [MAC_ENTITLEMENTS, MAC_INFO, RELEASE_WORKFLOW])

    def test_the_mac_app_is_signed_to_ask_for_the_microphone(self):
        self.assert_no_problems(mac_microphone_problems(tracked_text()))

    def test_ratchet_reports_growth_new_files_and_unrecorded_falls(self):
        recorded = {"same.rs": 2, "grew.rs": 1, "fell.rs": 3, "gone.rs": 1}
        found = {"same.rs": 2, "grew.rs": 2, "fell.rs": 1, "new.rs": 1}
        self.assertEqual(ratchet_problems("rule", recorded, found, "Remove it."), [
            "fell.rs: rule is recorded at 3 and found 1. Lower its entry in scripts/repo-rules.json to 1, deleting it at 0, so the record stays exact.",
            "gone.rs: rule is recorded at 1 and found 0. Lower its entry in scripts/repo-rules.json to 0, deleting it at 0, so the record stays exact.",
            "grew.rs: rule is recorded at 1 and found 2. Remove it.",
            "new.rs: rule is recorded at 0 and found 1. Remove it.",
        ])

    def test_record_is_sorted_with_one_entry_per_line(self):
        canonical = dict(RECORD, markdown_files=sorted(RECORD["markdown_files"]))
        self.assertEqual(RECORD_TEXT, json.dumps(canonical, indent=2, sort_keys=True) + "\n",
                         "Rewrite scripts/repo-rules.json with sorted keys, a sorted markdown_files list and one entry per line.")


if __name__ == "__main__":
    unittest.main()
