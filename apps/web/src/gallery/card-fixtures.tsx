import type { DecisionLine } from "../ui/cards/decision-row";
import type { CardFact } from "../ui/cards/fact-list";
import type { PlanNote, PlanQuestion } from "../plan-notes";
import type { ReportLine } from "../ui/cards/report-row";
import type { ProposalStage } from "../ui/cards/plan-proposal";
import type { QuestionNote, QuestionOption } from "../ui/cards/question-card";
import type { SetupAgent } from "../ui/cards/setup-agents-card";
import type { SetupProject } from "../ui/cards/setup-projects-card";
import type { SetupAgents } from "../shell/first-run-cards";
import type { FolderContents, Places } from "../folders-api";
import type { CeoChoice } from "../ui/cards/setup-ceo-card";
import type { AgentCommand } from "../stream-items";

export const QUESTION_NOTES: readonly QuestionNote[] = [
  { text: "The checkout test fails about 1 run in 12." },
  { text: "Fixing it holds the release about 40 minutes.", isStrong: true },
];

export const QUESTION_OPTIONS: readonly QuestionOption[] = [
  { id: "fix", label: "Fix the race first", isRecommended: true },
  { id: "quarantine", label: "Quarantine the test and ship" },
  { id: "wait", label: "Wait for the next release" },
];

export const RUN_FACTS: readonly CardFact[] = [
  { icon: "folder", text: "shop-api" },
  { icon: "terminal", text: "bash" },
  { icon: "shield", text: "Changes the staging database" },
];

export const PERMISSION_FACTS: readonly CardFact[] = [
  { icon: "wrench", text: "Execute" },
  { icon: "folder", text: "/projects/shop-api" },
];

export const OUTSIDE_FACTS: readonly CardFact[] = [
  { icon: "wrench", text: "Execute" },
  { icon: "folder", text: "/home/owner/notes" },
  { icon: "warning", tone: "waiting", text: "Outside the sandbox" },
];

export const CHANGE_FACTS: readonly CardFact[] = [
  { icon: "wrench", text: "Edit" },
  { icon: "folder", text: "/projects/shop-api" },
];

export const STEP_FACTS: readonly CardFact[] = [{ icon: "shield", text: "Kept in your keychain. Goblins never see it." }];

export const REVIEW_FACTS: readonly CardFact[] = [
  { icon: "check", tone: "working", text: "Build, 14 tests, review by Moss" },
  {
    icon: "diff",
    text: (
      <>
        <span className="text-working">+34</span>
        <span className="text-danger">-3</span>
        in 3 files
      </>
    ),
  },
  { icon: "repo", text: "fix/login-refresh into main" },
];

const PIP = { persona: "builder", name: "Pip" };
const MOSS = { persona: "reviewer", name: "Moss" };
const CEO = { persona: "ceo", name: "CEO" };

export const AWAY_PROBLEMS: readonly CardFact[] = [
  { icon: "warning", tone: "danger", text: "Saved when Away was reset" },
  { icon: "alert", text: "12 more of what was done through the owner's API in this stretch is not listed, past the first 500" },
];

export const AWAY_FINISHED: readonly ReportLine[] = [
  { id: "login", icon: "merge", title: "Login tests", detail: "Pip, Atlas, merged", goblin: PIP },
  { id: "export", icon: "warning", title: "Export speed", detail: "Atlas, the branch changed after it was checked", goblin: null },
  { id: "old", icon: "close", title: "Old export", detail: "Studio, cancelled", goblin: null },
];

export const AWAY_DECISIONS: readonly DecisionLine[] = [
  { seq: 4, question: "Which schema should the export use?", detail: "Chose v2, for you", options: ["v1", "v2"], evidence: "v2 keeps the old readers working.", changedTo: null, goblin: CEO },
  { seq: 5, question: "Retry the flaky checkout test?", detail: "Chose retry twice, for Pip", options: ["retry twice", "quarantine"], evidence: "It failed 1 run in 12.", changedTo: null, goblin: CEO },
  { seq: 6, question: "Keep the old export endpoint?", detail: "Chose keep it, for you", options: ["keep it", "remove it"], evidence: "Two clients still call it.", changedTo: "Remove it after the next release", goblin: CEO },
];

export const AWAY_ACTS: readonly ReportLine[] = [
  { id: "merge", icon: "merge", title: "Merge started", detail: "Atlas, in your name", goblin: null },
  { id: "permission", icon: "shield", title: "Answered a permission request", detail: "Moss, in your name", goblin: MOSS },
  { id: "connector", icon: "plug", title: "Declined a connector call", detail: "Github, Atlas, in your name", goblin: null },
  { id: "message", icon: "comment", title: "Message to the CEO", detail: "Ship it once the checks pass.", goblin: CEO },
  { id: "unknown", icon: "question", title: "An action this screen does not know", detail: "in your name", goblin: null },
];

export const AWAY_NEEDS: readonly ReportLine[] = [
  { id: "sign-in", icon: "key", title: "Sign in to the registry", detail: "CEO, needs your sign-in", goblin: CEO },
  { id: "land", icon: "merge", title: "Login tests", detail: "Pip, Atlas, waiting to land", goblin: PIP },
  { id: "run", icon: "shield", title: "npm run test:e2e", detail: "Moss, permission to run", goblin: MOSS },
];

export const AWAY_UNDER_WAY: readonly ReportLine[] = [{ id: "docs", icon: "task", title: "Docs update", detail: "Moss, Studio, reviewing", goblin: MOSS }];

const agent = (id: string, name: string, status: SetupAgent["status"]): SetupAgent => ({ id, name, harness: id, status });

export const SETUP_AGENTS: SetupAgents = {
  shown: [agent("claude-acp", "Claude Code", "signed-in"), agent("codex-acp", "Codex", "found"), agent("pi-acp", "Pi", "missing"), agent("gemini", "Gemini CLI", "signed-in")],
  more: [agent("amp-acp", "Amp", "missing"), agent("cursor", "Cursor", "missing"), agent("github-copilot-cli", "GitHub Copilot", "missing"), agent("goose", "goose", "missing"), agent("opencode", "OpenCode", "missing")],
};

export const SETUP_AGENTS_EVERY_STATE: SetupAgents = {
  shown: [
    agent("claude-acp", "Claude Code", "installing"),
    agent("codex-acp", "Codex", "signing-in"),
    agent("pi-acp", "Pi", "unavailable"),
    agent("gemini", "Gemini CLI", "installed"),
    agent("opencode", "OpenCode", "failed"),
    agent("quill", "Quill", "install-failed"),
  ],
  more: [],
};

export const SETUP_PROJECTS: readonly SetupProject[] = [
  { id: "atlas", name: "atlas" },
  { id: "shop-api", name: "shop-api" },
];

const inDev = (name: string, changedAt: number | null) => ({ name, path: `/mnt/c/dev/${name}`, shown: `C:\\dev\\${name}`, changed_at_ms: changedAt });

export const SETUP_PLACES: Places = {
  suggested: { path: "/mnt/c/dev", shown: "C:\\dev" },
  new_folder: { path: "/mnt/c/Users/dana/Projects", shown: "C:\\Users\\dana\\Projects" },
  shortcuts: [
    { name: "Home", path: "/mnt/c/Users/dana", shown: "C:\\Users\\dana" },
    { name: "C:", path: "/mnt/c", shown: "C:\\" },
    { name: "D:", path: "/mnt/d", shown: "D:\\" },
  ],
};

export const SETUP_FOLDER: FolderContents = {
  folder: { path: "/mnt/c/dev", shown: "C:\\dev" },
  parent: { path: "/mnt/c", shown: "C:\\" },
  folders: [inDev("atlas", 3), inDev("notes", null), inDev("shop-api", 2), inDev("studio", 1)],
  is_truncated: false,
};

export const CEO_CHOICES: readonly CeoChoice[] = [
  { id: "opus", name: "Opus 5.5", harness: "claude", isRecommended: true },
  { id: "codex", name: "GPT-5.5 Codex", harness: "codex" },
  { id: "pi", name: "Pi", harness: "pi" },
];

export const PLAN_STAGE_ROWS: readonly (readonly { id: string; title: string; detail: string }[])[] = [
  [{ id: "charge", title: "Retry failed charges", detail: "Atlas" }],
  [{ id: "banner", title: "Show the retry banner", detail: "Studio" }],
];

export const CHARGE_TEXT = "Retry a failed charge up to three times with a growing delay, then hand the order to support.";
export const BANNER_TEXT = "Tell the customer the charge is being retried, in a banner on the account page.";
export const PICTURE_TITLE = "Account page";
const QUOTED = "up to three times";
const QUOTE_START = CHARGE_TEXT.indexOf(QUOTED);

export const PLAN_NOTES: readonly PlanNote[] = [
  {
    id: 1,
    anchor: { kind: "phrase", component_id: "charge:0", start: QUOTE_START, end: QUOTE_START + QUOTED.length, quote: QUOTED },
    target: `“${QUOTED}”`,
    text: "Two is enough. The bank blocks the third.",
  },
  { id: 2, anchor: { kind: "part", component_id: "stages", part_id: "banner" }, target: "Show the retry banner", text: "Hold this until the retries pass review." },
  { id: 3, anchor: { kind: "point", component_id: "banner:1", x: 0.8, y: 0.25 }, target: `${PICTURE_TITLE}, top right`, text: "Put the banner here, beside the greeting." },
  { id: 4, anchor: { kind: "question", question_id: "attempts", option_id: "two" }, target: "How many retries?", text: "Two" },
];

export const PLAN_QUESTION: PlanQuestion = {
  id: "attempts",
  question: "How many retries?",
  options: [
    { id: "two", label: "Two" },
    { id: "three", label: "Three" },
  ],
  recommended: "three",
  node_id: "charge",
};

export const PROPOSAL_STAGE_ROWS: readonly (readonly ProposalStage[])[] = [
  [{ id: "research", persona: "researcher", title: "Research", goblinName: "Wren", harness: "gemini", model: "Gemini 3 Pro", skillCount: 0, connectorCount: 2 }],
  [{ id: "design", persona: "designer", title: "Design", goblinName: "Iris", harness: "claude", model: "Opus 5.5 high", skillCount: 2, connectorCount: 1 }],
  [{ id: "build", persona: "builder", title: "Build", goblinName: "Pip", harness: "codex", model: "GPT-5.5 Codex", skillCount: 1, connectorCount: 0 }],
  [
    { id: "review", persona: "reviewer", title: "Review", goblinName: "Moss", harness: "claude", model: "Sonnet 5.5", skillCount: 0, connectorCount: 0 },
    { id: "test", persona: "tester", title: "Test", goblinName: "Fig", harness: "pi", model: "Pi", skillCount: 0, connectorCount: 1 },
  ],
];

export const ROUTING_AXES: readonly string[] = ["coding", "reasoning", "speed", "cost", "context", "tools"];

type StageRoutingFixture = { need: readonly number[]; fit: readonly number[]; facts: readonly CardFact[] };

export const STAGE_ROUTING: Readonly<Record<string, StageRoutingFixture>> = {
  research: {
    need: [0.3, 0.7, 0.6, 0.5, 0.9, 0.7],
    fit: [0.4, 0.7, 0.7, 0.6, 0.95, 0.7],
    facts: [
      { icon: "gauge", text: "Wide lane, classed by JEV" },
      { harness: "claude", text: "Falls back to Opus" },
      { icon: "plug", text: "Mobbin, Context7" },
    ],
  },
  design: {
    need: [0.55, 0.8, 0.5, 0.4, 0.4, 0.8],
    fit: [0.9, 0.5, 0.5, 0.4, 0.5, 0.8],
    facts: [
      { icon: "gauge", text: "Deep lane, classed by JEV" },
      { harness: "codex", text: "Falls back to Codex" },
      { icon: "spark", text: "frontend-design, shadcn" },
      { icon: "plug", text: "Mobbin" },
    ],
  },
  build: {
    need: [0.9, 0.5, 0.6, 0.5, 0.6, 0.6],
    fit: [0.95, 0.6, 0.6, 0.5, 0.6, 0.7],
    facts: [
      { icon: "gauge", text: "Code lane, classed by JEV" },
      { harness: "claude", text: "Falls back to Sonnet" },
      { icon: "spark", text: "tdd" },
    ],
  },
  review: {
    need: [0.7, 0.8, 0.5, 0.6, 0.6, 0.4],
    fit: [0.7, 0.75, 0.6, 0.7, 0.6, 0.5],
    facts: [
      { icon: "gauge", text: "Fast lane, classed by JEV" },
      { harness: "codex", text: "Falls back to Codex" },
    ],
  },
  test: {
    need: [0.6, 0.4, 0.8, 0.7, 0.4, 0.6],
    fit: [0.5, 0.4, 0.8, 0.8, 0.4, 0.6],
    facts: [
      { icon: "gauge", text: "Fast lane, classed by JEV" },
      { harness: "claude", text: "Falls back to Sonnet" },
      { icon: "plug", text: "Chrome" },
    ],
  },
};

export const SLASH_COMMANDS: readonly AgentCommand[] = [
  { name: "review", description: "Check the current changes", inputHint: "path" },
  { name: "tdd", description: "Write the failing test first", inputHint: "" },
  { name: "compact", description: "Free up context", inputHint: "" },
  { name: "pr-review", description: "", inputHint: "number" },
];
