import importlib.util
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "production_preflight", Path(__file__).with_name("production-preflight.py")
)
PREFLIGHT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PREFLIGHT)

AGENTS = {
    "Claude Code": r"claude(?:[ -]?(?:code|agent|acp))?",
    "Codex": r"codex(?:-acp)?",
    "Pi": r"pi(?:[ -]acp)?",
    "OpenCode": r"open[ -]?code",
    "Gemini CLI": r"gemini(?:[ -]cli)?",
}
NEGATIVE = re.compile(r"\b(?:not |isn't |aren't |no )(?:yet )?(?:supported|qualified|support for)\b", re.I)
CLAIM = re.compile(
    r"\b(?:works|work with|supports|support for|qualifies|qualified|supported(?! (?:Linux|Windows|macOS)\b))\b",
    re.I,
)


def named_agents(text):
    return {name for name, pattern in AGENTS.items() if re.search(rf"\b{pattern}\b", text, re.I)}


def qualified_agents(plan):
    passed = set()
    for gate, (_, configuration, method, limitations) in PREFLIGHT.passing_evidence(plan):
        if gate != "B02" or re.search(r"\b(?:fixtures?|stand-ins?|mock|simulated)\b",
                                      f"{configuration} {method} {limitations}", re.I):
            continue
        agents = named_agents(f"{configuration} {method}")
        if len(agents) == 1:
            passed.update(agents)
    return passed


def public_copy(path):
    path = Path(path.lower())
    if path.name in {"readme.md", "changelog.md"} or path.as_posix() == ".github/workflows/release.yml":
        return True
    if path.suffix not in {".md", ".mdx", ".txt", ".html", ".js", ".jsx", ".ts", ".tsx",
                           ".astro", ".vue", ".svelte", ".json"}:
        return False
    return (bool({"site", "website", "www", "releases", "release-notes"} & set(path.parts))
            or path.stem in {"release", "releases"}
            or path.stem.startswith(("release-note", "release_note", "releasenote"))
            or (path.as_posix().startswith(("apps/web/src/", "apps/web/public/")) and ".test." not in path.name)
            or path.as_posix() == "apps/web/index.html")


def unverified_claims(text, passed):
    problems = []
    plain = re.sub(r"<[^>\n]+>|[*_~`]", "", text)
    for sentence in re.finditer(r"\S.*?(?:[.!?;](?=\s)|\n\s*\n|\Z)", plain, re.S):
        statement = NEGATIVE.sub("", " ".join(sentence.group().split()))
        if CLAIM.search(statement):
            for agent in sorted(named_agents(statement) - passed):
                problems.append((plain.count("\n", 0, sentence.start()) + 1, agent))
    return problems


class AgentClaimTests(unittest.TestCase):
    evidence = (
        "- Evidence B02 | PASS | 0123456789abcdef0123456789abcdef01234567 | Ubuntu | "
        "Codex 1.0 | Live qualification | One account | <https://example.org/run>"
    )

    def test_claims_need_a_pass_for_each_named_agent(self):
        passed = qualified_agents(self.evidence)
        for sentence, missing in [
            ("Codex works.", []),
            ("Pi is supported on Linux.", ["Pi"]),
            ("**Claude Code** and Codex are supported.", ["Claude Code"]),
            ("Supported agents: Pi, Gemini CLI and OpenCode.", ["Gemini CLI", "OpenCode", "Pi"]),
            ("Goblins supports claude-acp.", ["Claude Code"]),
            ("<b>Gemini CLI</b> is qualified.", ["Gemini CLI"]),
            ("Works with pi-acp.", ["Pi"]),
            ("<p>OpenCode\n is supported.</p>", ["OpenCode"]),
            ("OpenCode is not yet qualified. Pi works.", ["Pi"]),
        ]:
            with self.subTest(sentence=sentence):
                problems = unverified_claims(sentence, passed)
                self.assertEqual(problems, [(1, name) for name in missing])

    def test_only_a_matching_live_b02_pass_counts(self):
        for plan in [
            "", "- [x] B02 Codex qualified live.",
            self.evidence.replace("B02", "B01"),
            self.evidence.replace("PASS", "FAIL"),
            self.evidence.replace("Live", "Fixture"),
            self.evidence.replace("Codex", "Codex and Pi"),
            self.evidence.replace("https:", "http:"),
            self.evidence.replace("Codex", "CodexTools"),
            self.evidence.replace("Codex", "ACP").replace("One account", "Codex excluded"),
        ]:
            with self.subTest(plan=plan):
                passed = qualified_agents(plan)
                self.assertEqual(passed, set())

    def test_probe_and_pending_wording_make_no_claim(self):
        text = ("Codex is given work once its probe passes.\n"
                "OpenCode and Gemini CLI are not yet qualified.\n"
                "Pi is not supported. The pipeline works.\n"
                "Claude/Pi reviewers require the supported Linux policy.")

        problems = unverified_claims(text, set())

        self.assertEqual(problems, [])

    def test_separate_runs_qualify_only_the_named_adapters(self):
        plan = "\n".join([self.evidence, self.evidence.replace("Codex", "pi-acp"),
                          self.evidence.replace("Codex", "ACP").replace("Live", "Claude Agent live")])

        passed = qualified_agents(plan)

        self.assertEqual(passed, {"Codex", "Pi", "Claude Code"})

    def test_public_sources_include_release_copy_and_site_pages(self):
        for path in ["README.md", "examples/README.md", "CHANGELOG.md", "docs/release-notes.md",
                     "releases/v2.md", "website/src/index.astro", "apps/web/src/ui/help/help-content.ts",
                     ".github/workflows/release.yml"]:
            with self.subTest(path=path):
                self.assertTrue(public_copy(path))

    def test_public_claims_have_recorded_live_runs(self):
        plan = (ROOT / "docs/production-acceptance.md").read_text(encoding="utf-8")
        passed = qualified_agents(plan)
        files = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT).decode().split("\0")

        problems = [
            f"{path}:{line}: {agent} has no recorded live B02 pass"
            for path in files if public_copy(path)
            for line, agent in unverified_claims((ROOT / path).read_text(encoding="utf-8"), passed)
        ]

        self.assertEqual(problems, [])
