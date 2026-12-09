import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { FEATURES } from "../src/feature-map.ts";
import { THEME_STORAGE_KEY } from "../src/theme.ts";
import { awayStretch, createFixtureController, isUnservedRoute, origin, sampleAwayReport } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

export const VIEWPORTS = { desktop: { width: 1440, height: 900 }, phone: { width: 390, height: 844 } };
export const QUEST_PROJECT = "task-login-fix";
export const QUEST_HEAD = "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20";
const QUEST_CHAT = "fix-chat";
const PICTURE = readFileSync(new URL("../src/assets/roster/brand/app-icon-192.png", import.meta.url));
const SESSION_SOURCE = [
  "use crate::auth::token::Token;",
  "",
  "pub struct Session {",
  "    token: Token,",
  "    refresh_at: u64,",
  "}",
  "",
  "impl Session {",
  "    pub fn new(token: Token) -> Self {",
  "        let refresh_at = token.expiry().saturating_sub(60);",
  "        Self { token, refresh_at }",
  "    }",
  "}",
  "",
].join("\n");
const QUEST_DIFF = [
  "diff --git a/src/auth/session.rs b/src/auth/session.rs",
  "index 1111111..2222222 100644",
  "--- a/src/auth/session.rs",
  "+++ b/src/auth/session.rs",
  "@@ -7,6 +7,7 @@ pub struct Session {",
  " impl Session {",
  "     pub fn new(token: Token) -> Self {",
  "-        let refresh_at = token.expiry();",
  "+        let refresh_at = token.expiry().saturating_sub(60);",
  "+        tracing::debug!(refresh_at, \"session refresh scheduled\");",
  "         Self { token, refresh_at }",
  "     }",
  " }",
  "diff --git a/src/legacy.rs b/src/legacy.rs",
  "deleted file mode 100644",
  "index 3333333..0000000",
  "--- a/src/legacy.rs",
  "+++ /dev/null",
  "@@ -1,2 +0,0 @@",
  "-pub fn old_refresh() {}",
  "-pub fn old_expiry() {}",
  "",
].join("\n");

const AWAY_FOR_MS = (3 * 60 + 12) * 60_000;

const row = (turn, seq, kind, text = null, data = {}, at = 0) => ({ seq, turn_id: turn.id, kind, text, data, created_at_ms: at });

function addCeo(fixture) {
  const turn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
  const chat = { id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [turn], takeovers: [] };
  fixture.chats.push(chat);
  fixture.ceoFixture = { project_id: "atlas", chat_id: chat.id };
  fixture.turnEvents.set(turn.id, [row(turn, 1, "message", "The workshop is open.")]);
  return chat;
}

function addGoblin(fixture) {
  const turn = { id: "pip-turn", session_id: "pip-session", state: "running", text: "Fix the failing login tests.", created_at_ms: 1, updated_at_ms: 1 };
  const usage = { turn_id: turn.id, used: 84_000, size: 200_000, cost: { amount: 0.42, currency: "USD" }, reported_at_ms: Date.now() };
  const chat = { id: "pip-chat", name: "Pip", title: "Implement login fix", kind: "codex", cwd: "/projects/atlas", model: null, created_at_ms: 3, updated_at_ms: 4, turns: [turn], takeovers: [], usage };
  fixture.chats.push(chat);
  fixture.tasks.push({
    id: "login-quest",
    project_id: "atlas",
    title: "Login tests",
    state: "implementing",
    worktree: null,
    worktree_project_id: "atlas-worktree",
    steps: [{ id: "implement", kind: "implement", state: "running", chat_id: chat.id }],
    repairs_used: 0,
    repairs_by_signature: {},
    freshness_restarts: 0,
    cleanup: "retained",
    created_at_ms: 3,
    updated_at_ms: 4,
  });
  const plan = { entries: [{ content: "Find the cause", status: "completed" }, { content: "Fix the refresh", status: "in_progress" }, { content: "Run the suite", status: "pending" }], truncated: false };
  fixture.turnEvents.set(turn.id, [
    row(turn, 1, "agent_plan", null, plan),
    row(turn, 2, "message", "The refresh timer starts after the token has expired."),
    row(turn, 3, "tool_start", null, { id: "a", name: "Read src/auth/session.rs" }, 1000),
    row(turn, 4, "tool_end", null, { id: "a" }, 1400),
    row(turn, 5, "tool_start", null, { id: "b", name: "Run cargo test login" }, 2000),
  ]);
  return turn;
}

function proposePlan(fixture, chatId) {
  const task = (projectId, title, instruction) => ({
    project_id: projectId,
    title,
    instruction,
    base: "HEAD",
    worker: { selection: { mode: "auto" } },
    reviewer: { selection: { mode: "auto" } },
    gate: { argv: ["cargo", "test"] },
    repair_budget: { total: 3, per_signature: 3 },
  });
  fixture.proposalSpecs.set("retry", {
    id: "plan-retry",
    title: "Checkout retry",
    max_active: 1,
    nodes: [
      { id: "charge", task: task("atlas", "Retry failed charges", "Retry a failed charge twice, then hand the order to support.") },
      { id: "banner", depends_on: ["charge"], task: task("studio", "Show the retry banner", "Tell the customer the charge is being retried.") },
    ],
  });
  fixture.proposals.push({ id: "retry", chat_id: chatId, created_at_ms: Date.now(), plan_id: "plan-retry", title: "Checkout retry", node_count: 2, project_ids: ["atlas", "studio"], state: "pending" });
}

export const PLAN_PICTURE = { version: 1, kind: "image", title: "App icon", path: "docs/app-icon.png", sha256: createHash("sha256").update(PICTURE).digest("hex") };

export function addRevisablePlan(fixture) {
  proposePlan(fixture, addCeo(fixture).id);
  fixture.proposals.at(-1).revision = 1;
  const banner = fixture.proposalSpecs.get("retry").nodes.find((node) => node.id === "banner").task;
  banner.instruction = `Show the banner on the account page, using the app icon.\n\n\`\`\`goblin-ui\n${JSON.stringify(PLAN_PICTURE)}\n\`\`\``;
  fixture.pictures.set(PLAN_PICTURE.path, PICTURE);
  fixture.isServingRevisions = true;
}

const WORDMARK = readFileSync(new URL("../src/assets/roster/brand/code-goblins-wordmark.png", import.meta.url));
const widget = (title, path, bytes) => `\`\`\`goblin-ui\n${JSON.stringify({ version: 1, kind: "image", title, path, sha256: createHash("sha256").update(bytes).digest("hex") })}\n\`\`\``;
const LONG_PLAN_STAGES = [
  {
    id: "research",
    project: "atlas",
    title: "Read the failed charges",
    instruction: [
      "Pull the last ninety days of failed charges from the payments log and group them by the reason the bank gave.",
      "Most failures are soft declines that pass on a second try. Hard declines such as a stolen card must never be retried, and the report has to say how many of those there were.",
      "Write the counts into the plan folder as a table, one row per reason, with the share of orders each reason affected.",
    ].join("\n\n"),
  },
  {
    id: "schema",
    project: "atlas",
    after: ["research"],
    title: "Add the retry table",
    instruction: [
      "Add a table that holds one row per charge waiting to be retried: the order, the attempt number, the next time to try and the last reason the bank gave.",
      "The table must survive a restart, so a retry that was due while the service was down is tried once when it comes back, not once per missed slot.",
      "Index it by the next time to try, because the worker reads the oldest due rows first and nothing else.",
    ].join("\n\n"),
  },
  {
    id: "charge",
    project: "atlas",
    after: ["schema"],
    title: "Retry failed charges",
    instruction: [
      "When a charge fails with a soft decline, write a retry row and try again after a growing delay: one hour, then six hours, then a day.",
      "After the last attempt, mark the order as needing support and stop. A hard decline goes to support at once and is never retried.",
      "Every attempt is logged with its reason, so support can see the whole history of an order without asking anyone.",
    ].join("\n\n"),
  },
  {
    id: "banner",
    project: "studio",
    after: ["schema"],
    title: "Show the retry banner",
    instruction: [
      "Tell the customer the charge is being retried, in a banner on the account page, with the time of the next attempt.",
      widget("App icon", "docs/app-icon.png", PICTURE),
      "The banner goes away by itself once the charge succeeds, and it never asks the customer to type the card again unless the bank refused it outright.",
    ].join("\n\n"),
  },
  {
    id: "rollout",
    project: "atlas",
    after: ["charge", "banner"],
    title: "Roll out the retries",
    instruction: [
      "Turn the retries on for one region first and watch the share of recovered orders for a week before turning them on anywhere else.",
      widget("Wordmark", "docs/wordmark.png", WORDMARK),
      "If recovered orders do not rise, or support tickets about double charges appear, turn the retries off and write up what went wrong before trying again.",
    ].join("\n\n"),
  },
];
export const LONG_PLAN_QUESTIONS = [
  {
    id: "schema-version",
    question: "Which schema version should the retry table use?",
    options: [
      { id: "v1", label: "Keep v1" },
      { id: "v2", label: "Move to v2" },
    ],
    recommended: "v2",
    node_id: "schema",
  },
  {
    id: "attempts",
    question: "How many times should a charge be retried?",
    options: [
      { id: "two", label: "Two" },
      { id: "three", label: "Three" },
      { id: "five", label: "Five" },
    ],
    recommended: "three",
    node_id: "charge",
  },
  {
    id: "region",
    question: "Where does the rollout start?",
    options: [
      { id: "eu", label: "Europe" },
      { id: "us", label: "United States" },
      { id: "all", label: "Everywhere at once" },
    ],
    node_id: "rollout",
  },
];

export function addLongPlan(fixture) {
  const chat = addCeo(fixture);
  const task = (stage) => ({
    project_id: stage.project,
    title: stage.title,
    instruction: stage.instruction,
    base: "HEAD",
    worker: { selection: { mode: "auto" } },
    reviewer: { selection: { mode: "auto" } },
    gate: { argv: ["cargo", "test"] },
    repair_budget: { total: 3, per_signature: 3 },
  });
  fixture.proposalSpecs.set("launch", {
    id: "plan-launch",
    title: "Checkout retries",
    max_active: 1,
    nodes: LONG_PLAN_STAGES.map((stage) => ({ id: stage.id, ...(stage.after ? { depends_on: stage.after } : {}), task: task(stage) })),
    questions: LONG_PLAN_QUESTIONS,
  });
  fixture.proposals.push({ id: "launch", chat_id: chat.id, created_at_ms: Date.now(), plan_id: "plan-launch", title: "Checkout retries", node_count: 5, project_ids: ["atlas", "studio"], state: "pending", revision: 1 });
  fixture.pictures.set("docs/app-icon.png", PICTURE);
  fixture.pictures.set("docs/wordmark.png", WORDMARK);
  fixture.isServingRevisions = true;
}

function addQuest(fixture) {
  const commit = "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20";
  const chat = (id, name, kind, state) => ({
    id,
    name,
    title: id,
    kind,
    cwd: "/projects/atlas",
    model: null,
    created_at_ms: 1,
    updated_at_ms: Date.now(),
    turns: [{ id: `${id}-turn`, session_id: `${id}-session`, state, text: "", created_at_ms: 1, updated_at_ms: 1 }],
    takeovers: [],
  });
  fixture.chats.push(chat("planner-chat", "Iris", "claude_code", "completed"), chat("pip-chat", "Pip", "codex", "completed"), chat("moss-chat", "Moss", "claude_code", "running"));
  fixture.tasks.push({
    id: "login-fix",
    project_id: "atlas",
    title: "Login timeout fix",
    state: "reviewing",
    worktree: null,
    worktree_project_id: "task-login-fix",
    steps: [
      { id: "plan", kind: "plan", state: "completed", chat_id: "planner-chat" },
      { id: "build", kind: "implement", state: "completed", chat_id: "pip-chat" },
      { id: "review", kind: "review", state: "running", chat_id: "moss-chat" },
      { id: "test", kind: "verify", state: "running", gate_id: "verify-login" },
    ],
    repairs_used: 0,
    repairs_by_signature: {},
    freshness_restarts: 0,
    gate_id: null,
    verified_fingerprint: null,
    plan: null,
    review: null,
    cleanup: "retained",
    last_error: null,
    created_at_ms: 9,
    updated_at_ms: 10,
  });
  const ran = (id, name, summary, evidence) => ({ id, name, result: "passed", summary, ran_by: { kind: "engine" }, commit, evidence: { receipt_id: `receipt-${id}`, findings: [], ...evidence } });
  fixture.questChecks.set("login-fix", {
    tier: "standard",
    stages: [
      { step_id: "plan", kind: "plan", depends_on: [], checks: [ran("acceptance-written", "Acceptance written", "4 checks", {})] },
      {
        step_id: "build",
        kind: "implement",
        depends_on: ["plan"],
        checks: [
          ran("type-check", "Type check", undefined, { command: ["npx", "tsc", "--noEmit"] }),
          ran("unit-tests", "Unit tests", "212 passed", { command: ["npm", "test"], output: "tests 212\npass 212\nfail 0" }),
        ],
      },
      { step_id: "review", kind: "review", depends_on: ["build"], checks: [{ ...ran("independent-review", "Review", "approved", {}), ran_by: { kind: "goblin", step_id: "review" } }] },
      {
        step_id: "test",
        kind: "verify",
        depends_on: ["build"],
        checks: [
          { ...ran("acceptance-tests", "Acceptance tests", "1 of 4 failed", { command: ["npm", "run", "test:browser"], findings: ["The refresh timer starts after the token has expired"] }), result: "failed" },
          { id: "product-test", name: "Product test", result: "not_run", ran_by: { kind: "goblin", step_id: "test" } },
        ],
      },
    ],
  });
  fixture.rules.set("atlas", [
    { id: "timers", name: "Timers", count: 9, previous_count: 11 },
    { id: "comments", name: "Comments", count: 1204, previous_count: 2160 },
    { id: "engine-sleeps", name: "Engine sleeps", count: 12, previous_count: 11 },
  ]);
}

function addTerminal(fixture) {
  fixture.sessions.push({ ...fixture.sessions[0], id: "terminal-atlas", address: "terminal-terminal-atlas", created_at_ms: 1, updated_at_ms: 1 });
}

function addConnectors(fixture) {
  fixture.catalog.document.auth_profiles.push({ id: "github-login", label: "GitHub login", enabled: true, kind: "bearer_token", readiness: "needs_login", project_roots: [] });
  fixture.catalog.document.mcp_servers.push(
    { id: "github", label: "GitHub", enabled: true, transport: { kind: "http", url: "https://mcp.example" }, auth_profile_id: "github-login", allowed_tools: ["search_issues", "create_issue"], approval_required: true, project_roots: [] },
    { id: "sentry", label: "Sentry", enabled: false, transport: { kind: "http", url: "https://mcp.example" }, allowed_tools: ["list_issues"], approval_required: false, project_roots: [] },
  );
  const call = (operation_id, tool, state, minutesAgo) => ({ operation_id, project_id: "atlas", server_id: "github", tool, state, result: null, error: null, created_at_ms: Date.now() - minutesAgo * 60_000 });
  fixture.operations.push(call("approval-search", "search_issues", "awaiting_approval", 0), call("issue-made", "create_issue", "complete", 30), call("issue-refused", "create_issue", "denied", 180));
  fixture.approvals.push({ operation_id: "approval-search", project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: { query: "login" }, created_at_ms: Date.now() });
}

export function addProjectFiles(fixture) {
  fixture.projectFiles.set("atlas", [
    "README.md",
    "Cargo.toml",
    "src/main.rs",
    "src/auth/session.rs",
    "src/auth/expiry.rs",
    "docs/diagram.png",
    "docs/manual.pdf",
    "logs/build.log",
  ]);
  fixture.fileContents.set("src/auth/session.rs", SESSION_SOURCE);
  fixture.fileRefusals.set("logs/build.log", "file exceeds the preview size limit");
  fixture.pictures.set("docs/diagram.png", PICTURE);
}

export function addPictureToStream(fixture, turnId) {
  const widget = { version: 1, kind: "image", title: "Login flow", path: "docs/diagram.png", sha256: createHash("sha256").update(PICTURE).digest("hex") };
  fixture.turnEvents.get(turnId).push(row({ id: turnId }, 2, "message", `The login flow is drawn here.\n\n\`\`\`goblin-ui\n${JSON.stringify(widget)}\n\`\`\``));
}

export function addBrowsers(fixture) {
  fixture.projects.push({ id: "shop", name: "Shop", cwd: "/projects/shop", created_at_ms: 0 });
  fixture.browsers = new Map([
    ["atlas", { address: "http://localhost:3000/login", driver: { who: "goblin", chat_id: "pip-chat", tool: "browser_click", refused: 0 }, grantsControl: true, closeReason: null }],
    ["shop", { address: "http://localhost:4000/", driver: { who: "nobody", chat_id: null, tool: null, refused: 0 }, grantsControl: true, closeReason: "the goblin's session ended" }],
  ]);
}

export function addQuestWork(fixture) {
  fixture.projects.push({ id: QUEST_PROJECT, name: "Login timeout fix", cwd: "/worktrees/task-login-fix", created_at_ms: 0 });
  const turn = { id: "fix-turn", session_id: "fix-session", state: "completed", text: "Fix the login timeout.", created_at_ms: 5, updated_at_ms: 6 };
  fixture.chats.push({ id: QUEST_CHAT, name: "Pip", title: "Login timeout fix", kind: "codex", cwd: "/worktrees/task-login-fix", model: null, created_at_ms: 5, updated_at_ms: 6, turns: [turn], takeovers: [] });
  fixture.turnEvents.set(turn.id, []);
  fixture.tasks.push({
    id: "login-fix",
    project_id: "atlas",
    title: "Login timeout fix",
    state: "reviewing",
    worktree: null,
    worktree_project_id: QUEST_PROJECT,
    steps: [{ id: "build", kind: "implement", state: "completed", chat_id: QUEST_CHAT }],
    repairs_used: 0,
    repairs_by_signature: {},
    freshness_restarts: 0,
    cleanup: "retained",
    created_at_ms: 9,
    updated_at_ms: 10,
  });
  fixture.changes.set(QUEST_PROJECT, { head: QUEST_HEAD, branch: null, summary: " M src/auth/session.rs\n?? src/auth/refresh.rs\n D src/legacy.rs\n", diff: QUEST_DIFF, truncated: false });
  fixture.fileContents.set("src/auth/refresh.rs", "pub fn refresh_before(expiry: u64) -> u64 {\n    expiry.saturating_sub(60)\n}\n");
  fixture.gates.push({
    id: "verify-login",
    project_id: QUEST_PROJECT,
    session_id: "format-check",
    status: "passed",
    command: ["cargo", "test"],
    verified_fingerprint: "tree-login",
    head: QUEST_HEAD,
    environment_digest: "local-default-v1",
    error: null,
    created_at_ms: 1,
    updated_at_ms: 2,
  });
}

export function addQuestHistory(fixture) {
  fixture.history.set(QUEST_PROJECT, [
    { id: QUEST_HEAD, subject: "Read the token expiry once", author: "goblins-bot", chat_id: QUEST_CHAT, committed_at_ms: Date.now() - 2 * 3_600_000 },
    { id: "9c1e44b0a7d2f5e8c3b6a9d0e1f2a3b4c5d6e7f8", subject: "Start the login timeout fix", author: "Moss", committed_at_ms: Date.now() - 26 * 3_600_000 },
  ]);
  fixture.commitDiffs.set(QUEST_HEAD, ["diff --git a/src/auth/token.rs b/src/auth/token.rs", "--- a/src/auth/token.rs", "+++ b/src/auth/token.rs", "@@ -3,2 +3,2 @@", " pub fn expiry(token: &Token) -> u64 {", "-    token.claims().exp", "+    token.expiry"].join("\n"));
}

const FIXTURE_STATES = {
  "first-run": (fixture) => {
    fixture.agents = {
      agents: [
        { id: "claude-code", name: "Claude Code", version: "2.1.228", state: "ready", reason: null },
        { id: "codex", name: "Codex", version: "0.147.0", state: "needs_sign_in", reason: null },
      ],
      available: [{ id: "opencode", name: "OpenCode", version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null }],
    };
  },
  ready: (fixture) => {
    addCeo(fixture);
  },
  crew: (fixture) => {
    addCeo(fixture);
    addGoblin(fixture);
  },
  steering: (fixture) => {
    addCeo(fixture);
    const turn = addGoblin(fixture);
    Object.assign(fixture.chats.at(-1), { kind: "pi", live_steering: { turn_id: turn.id, available: true, operations: [] } });
  },
  streaming: (fixture) => {
    const chat = addCeo(fixture);
    const turn = { id: "ceo-turn", session_id: "api-cleanup", state: "running", text: "Fix the failing login tests on atlas.", created_at_ms: 2, updated_at_ms: 2 };
    chat.turns.push(turn);
    const commands = [{ name: "review", description: "Check the current changes", input_hint: "path" }, { name: "compact", description: "Free up context" }];
    fixture.turnEvents.set(turn.id, [
      row(turn, 1, "text_delta", "On it. Pip has the fix and Moss will check the patch."),
      row(turn, 2, "tool_start", null, { id: "t1", name: "Read" }, 1000),
      row(turn, 3, "tool_end", null, { id: "t1" }, 1800),
      row(turn, 4, "tool_start", null, { id: "t2", name: "mcp__github__search_issues" }, 2000),
      row(turn, 5, "available_commands", null, { commands }),
    ]);
  },
  "waiting-question": (fixture) => {
    addCeo(fixture);
    fixture.question.answer = null;
  },
  "waiting-permission": (fixture) => {
    addCeo(fixture);
    const turn = addGoblin(fixture);
    fixture.permissions = [
      {
        id: "22222222-2222-4222-8222-222222222222",
        chat_id: "pip-chat",
        turn_id: turn.id,
        title: "cargo test login -- --nocapture",
        tool_kind: "execute",
        options: [{ index: 0, kind: "allow_once", label: "Run tests" }, { index: 1, kind: "reject_once", label: "Deny" }],
        created_at_ms: Date.now(),
        expires_at_ms: Date.now() + 300_000,
      },
    ];
  },
  "waiting-approval": (fixture) => {
    addCeo(fixture);
    fixture.approvals.push({ operation_id: "approval-search", project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: { query: "login" }, created_at_ms: Date.now() });
  },
  "waiting-plan": (fixture) => {
    proposePlan(fixture, addCeo(fixture).id);
  },
  "reviewing-plan": addRevisablePlan,
  "reviewing-long-plan": addLongPlan,
  quests: (fixture) => {
    addCeo(fixture);
    addQuest(fixture);
  },
  terminals: (fixture) => {
    addCeo(fixture);
    addTerminal(fixture);
  },
  connectors: (fixture) => {
    addCeo(fixture);
    addConnectors(fixture);
  },
  "away-saving": (fixture) => {
    addCeo(fixture);
    const stretch = awayStretch("away-1", Date.now() - AWAY_FOR_MS);
    fixture.away.switch = { state: "turning_off", stretch, ending: { ended_at_ms: Date.now(), turned_off_by: { by: "owner_api" } } };
  },
  "away-unreadable": (fixture) => {
    addCeo(fixture);
    fixture.away.openStretch = awayStretch("away-1", Date.now() - AWAY_FOR_MS);
    fixture.away.switch = { state: "unreadable", reason: "its stored record is not a known switch state" };
  },
  "away-report": (fixture) => {
    addCeo(fixture);
    addGoblin(fixture);
    fixture.away.nextReport = sampleAwayReport();
    fixture.away.awayForMs = AWAY_FOR_MS;
    fixture.away.save(awayStretch("away-1", Date.now() - AWAY_FOR_MS), false);
  },
  files: (fixture) => {
    const ceo = addCeo(fixture);
    addProjectFiles(fixture);
    addPictureToStream(fixture, ceo.turns[0].id);
  },
  git: (fixture) => {
    addCeo(fixture);
    addQuestWork(fixture);
    addQuestHistory(fixture);
  },
  browsers: (fixture) => {
    addCeo(fixture);
    addGoblin(fixture);
    addBrowsers(fixture);
  },
};

export function fixtureFor(state) {
  const fixture = createFixtureController();
  fixture.permissions = [];
  fixture.question.answer = { kind: "skip" };
  fixture.isScriptingTurns = true;
  if (state !== null) FIXTURE_STATES[state](fixture);
  return fixture;
}

const escapeForPattern = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

async function perform(page, step) {
  if (step.kind === "open") {
    await page.goto(`${origin}/${step.address}`);
    return;
  }
  if (step.kind === "type") {
    await page.getByRole("textbox", { name: step.field, exact: true }).fill(step.text);
    return;
  }
  if (step.kind === "select") {
    const words = await page.getByText(step.text, { exact: true }).boundingBox();
    await page.mouse.move(words.x + 2, words.y + words.height / 2);
    await page.mouse.down();
    await page.mouse.move(words.x + words.width - 2, words.y + words.height / 2, { steps: 8 });
    await page.mouse.up();
    return;
  }
  if (step.kind === "drag") {
    const title = await page.getByRole("region", { name: step.tile, exact: true }).locator("header").getByRole("heading", { name: step.tile, exact: true }).boundingBox();
    const over = await page.getByRole("region", { name: step.over, exact: true }).boundingBox();
    await page.mouse.move(title.x + title.width / 2, title.y + title.height / 2);
    await page.mouse.down();
    await page.mouse.move(over.x + over.width / 2, over.y + over.height / 2, { steps: 8 });
    return;
  }
  const scope = step.within ? page.locator(`[data-feature="${step.within}"]`) : page;
  const name = step.isNamePrefix ? new RegExp(`^${escapeForPattern(step.name)}`) : step.name;
  await scope.getByRole(step.role, { name, exact: true }).click();
}

function describe(step) {
  if (step.kind === "open") return `opening ${step.address}`;
  if (step.kind === "type") return `typing ${step.text} into ${step.field}`;
  if (step.kind === "drag") return `dragging ${step.tile} over ${step.over}`;
  if (step.kind === "select") return `selecting ${step.text}`;
  return `pressing the ${step.role} ${step.name}${step.within ? ` in ${step.within}` : ""}`;
}

function hasLoaded() {
  return ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^(?:Loading|Opening|Checking|Looking)\b/.test(line.textContent.trim()));
}

function hasLoadedImages() {
  return [...document.images].every((image) => image.complete);
}

async function settle(page) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await page.waitForFunction(hasLoadedImages);
}

export function hasPassed(report) {
  return report.reached && report.errors.length === 0 && Object.values(report.checks).every((offenders) => offenders.length === 0);
}

export async function driveFeature(browser, id, { theme, width, out }) {
  const feature = FEATURES[id];
  const report = { feature: { id, name: feature.name }, options: { theme, width }, reached: false, problem: null, checks: null, errors: [], picture: out };
  const steps = feature.reach[width];
  if (!steps) return { ...report, problem: `${feature.name} is not shown at ${width} width`, picture: null };
  const fixture = fixtureFor(feature.state);
  const context = await browser.newContext({
    viewport: VIEWPORTS[width],
    serviceWorkers: "block",
    storageState: { cookies: [], origins: [{ origin, localStorage: [{ name: THEME_STORAGE_KEY, value: theme }] }] },
  });
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  const page = await context.newPage();
  page.on("pageerror", (error) => report.errors.push(error.message));
  page.on("console", (message) => {
    const { url } = message.location();
    if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) report.errors.push(message.text());
  });
  let activity = "opening the app";
  try {
    await fixture.install(page);
    await page.goto(origin);
    for (const step of steps) {
      activity = describe(step);
      await perform(page, step);
    }
    activity = `waiting for the mark ${feature.mark}`;
    await page.locator(`[data-feature="${feature.mark}"]`).first().waitFor();
    if (feature.state !== null) await page.waitForFunction(hasLoaded);
    report.reached = true;
    activity = "running the design checks";
    if (steps.at(-1)?.kind !== "drag") await page.mouse.move(0, 0);
    await settle(page);
    report.checks = await page.evaluate(inspectUi);
  } catch (error) {
    report.problem = `${activity}: ${error.message.split("\n")[0]}`;
  } finally {
    await mkdir(path.dirname(out), { recursive: true });
    await page.screenshot({ path: out });
    await context.close();
  }
  return report;
}
