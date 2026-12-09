import type { Stat } from "../ui/stream/stat-group";
import type { DecisionLine } from "../ui/cards/decision-row";
import type { CardFact } from "../ui/cards/fact-list";
import type { ReportLine } from "../ui/cards/report-row";
import type { FlowNode } from "../ui/cards/flow-diagram";
import type { PlanNote } from "../ui/cards/plan-review";
import type { ProposalStage } from "../ui/cards/plan-proposal";
import type { QuestionNote, QuestionOption } from "../ui/cards/question-card";
import type { SetupAgent } from "../ui/cards/setup-agents-card";
import type { SetupProject } from "../ui/cards/setup-projects-card";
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

export const AWAY_STATS: readonly Stat[] = [
  { value: "2", label: "finished" },
  { value: "3", label: "decided" },
  { value: "1", label: "needs you", tone: "waiting" },
  { value: "1", label: "under way" },
];

export const AWAY_QUIET_STATS: readonly Stat[] = [
  { value: "0", label: "finished" },
  { value: "0", label: "decided" },
  { value: "0", label: "need you" },
  { value: "0", label: "under way" },
];

export const AWAY_FACTS: readonly CardFact[] = [{ icon: "alert", tone: "waiting", text: "Sign in to the registry, needs your sign-in" }];

export const AWAY_QUIET_FACTS: readonly CardFact[] = [
  { icon: "check", text: "Nothing needs you" },
  { icon: "warning", tone: "danger", text: "Saved when Away was reset" },
];

export const AWAY_FINISHED: readonly ReportLine[] = [
  { id: "login", icon: "check", title: "Login tests", detail: "Atlas, done" },
  { id: "export", icon: "close", title: "Old export", detail: "Studio, cancelled" },
];

export const AWAY_DECISIONS: readonly DecisionLine[] = [
  { seq: 4, question: "Which schema should the export use?", detail: "Chose v2, for you", options: ["v1", "v2"], evidence: "v2 keeps the old readers working.", changedTo: null },
  { seq: 5, question: "Retry the flaky checkout test?", detail: "Chose retry twice, for Login tests", options: ["retry twice", "quarantine"], evidence: "It failed 1 run in 12.", changedTo: null },
  { seq: 6, question: "Keep the old export endpoint?", detail: "Chose keep it, for you", options: ["keep it", "remove it"], evidence: "Two clients still call it.", changedTo: null },
];

export const AWAY_ACTS: readonly ReportLine[] = [{ id: "merge", icon: "merge", title: "Merge started", detail: "Atlas, in your name" }];

export const AWAY_NEEDS: readonly ReportLine[] = [{ id: "sign-in", icon: "key", title: "Sign in to the registry", detail: "needs your sign-in" }];

export const AWAY_UNDER_WAY: readonly ReportLine[] = [{ id: "docs", icon: "task", title: "Docs update", detail: "Studio, implementing" }];

export const SETUP_AGENTS: readonly SetupAgent[] = [
  { id: "claude", name: "Claude Code", harness: "claude", status: "signed-in" },
  { id: "codex", name: "Codex", harness: "codex", status: "found" },
  { id: "gemini", name: "Gemini CLI", harness: "gemini", status: "missing" },
  { id: "pi", name: "Pi", harness: "pi", status: "signed-in" },
];

export const SETUP_AGENTS_EVERY_STATE: readonly SetupAgent[] = [
  ...SETUP_AGENTS,
  { id: "lantern", name: "Lantern", harness: "lantern", status: "installed" },
  { id: "quill", name: "Quill", harness: "quill", status: "failed", reason: "no reply to its probe" },
  { id: "opencode", name: "OpenCode", harness: "opencode", status: "install-failed", reason: "the download stopped" },
  { id: "goose", name: "Goose", harness: "goose", status: "unavailable", reason: "no build for this platform" },
];

export const SETUP_PROJECTS: readonly SetupProject[] = [
  { id: "atlas", name: "atlas", path: "/home/dana/code/atlas" },
  { id: "shop-api", name: "shop-api", path: "/home/dana/code/shop-api" },
];

export const CEO_CHOICES: readonly CeoChoice[] = [
  { id: "opus", name: "Opus 5.5", harness: "claude", isRecommended: true },
  { id: "codex", name: "GPT-5.5 Codex", harness: "codex" },
  { id: "pi", name: "Pi", harness: "pi" },
];

export const PLAN_NOTES: readonly PlanNote[] = [
  { target: "up to three times", text: "Two is enough. The bank blocks the third." },
  { target: "Retry queue", text: "Reuse the jobs table instead of a new one." },
  { target: "Receipt page", text: "Put the banner above the totals." },
];

export const PLAN_NODES: readonly FlowNode[] = [
  { label: "Cart", x: 10, y: 18, width: 120 },
  { label: "Charge", x: 200, y: 18, width: 120 },
  { label: "Receipt", x: 400, y: 18, width: 110 },
  { label: "Retry queue", x: 190, y: 100, width: 140, isMarked: true, pin: 2 },
];

export const PLAN_LINKS: readonly string[] = ["M130 40h60", "M330 40h60", "M260 62v36"];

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
