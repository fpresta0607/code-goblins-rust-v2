import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { FEATURES } from "../src/feature-map.ts";
import { THEME_STORAGE_KEY } from "../src/theme.ts";
import { addShowPicture, createFixtureController, isUnservedRoute, origin, serveShows } from "./fixture-controller.mjs";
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

const SHOW_PICTURES = Object.fromEntries(
  ["login-mockup.png", "checkout-before.png", "checkout-after.png", "checkout-retry-map.png", "export-dashboard.jpg"].map((name) => [name, readFileSync(new URL(`../src/assets/shows/${name}`, import.meta.url))]),
);
const CREW_NAMES = ["Pip", "Moss", "Fern", "Iris", "Rollo", "Hazel", "Otis", "Wren", "Fig", "Bramble", "Juniper", "Sorrel", "Tansy", "Rook", "Briar", "Clover", "Nettle", "Thistle", "Basil", "Sage"];
const CREW_QUESTS = [
  "Login timeout fix",
  "Session cleanup",
  "Export speed",
  "Dark mode",
  "Checkout retry",
  "Upload limits",
  "Billing emails",
  "Audit log",
  "Onboarding tour",
  "Rate limiter",
  "Image resize",
  "Search ranking",
  "Webhook retries",
  "Profile page",
  "Cache warmup",
  "Report export",
  "Invite flow",
  "Settings polish",
  "Mobile nav",
  "Error pages",
];
const CREW_STAGES = ["implement", "review", "verify", "plan", "implement", "finish", "implement"];
const CREW_STEPS = ["Running cargo test login", "Reading src/auth/session.rs", "Comparing the checkout screenshots", "Writing the retry queue", "Searching for slow exports"];
export const WAITING_CREW = [3, 9, 15];
const DONE_CREW = [6, 13];
const LOGIN_DIAGRAM = {
  version: 1,
  kind: "diagram",
  title: "Login refresh",
  nodes: [
    { id: "browser", label: "Browser", x: 0, y: 0 },
    { id: "session", label: "Session", x: 50, y: 0 },
    { id: "tokens", label: "Token store", x: 100, y: 0 },
    { id: "timer", label: "Refresh timer", x: 50, y: 100 },
  ],
  edges: [
    { from: "browser", to: "session" },
    { from: "session", to: "tokens" },
    { from: "session", to: "timer" },
  ],
};
const SUITE_CHART = { version: 1, kind: "bar", title: "Suite time", unit: "s", items: [{ label: "before", value: 41 }, { label: "after", value: 12 }] };
const SESSION_CHANGE = {
  path: "src/auth/session.rs",
  added: 2,
  removed: 1,
  lines: [
    { tone: "context", text: "pub fn new(token: Token) -> Self {" },
    { tone: "remove", text: "    let refresh_at = token.expiry();" },
    { tone: "add", text: "    let refresh_at = token.expiry().saturating_sub(60);" },
    { tone: "add", text: "    tracing::debug!(refresh_at, \"session refresh scheduled\");" },
    { tone: "context", text: "    Self { token, refresh_at }" },
  ],
};
const SHOW_LINES = {
  picture: "Look at this, Overlord.",
  pair: "Before and after, fresh from the workshop.",
  diagram: "Here is how it fits together.",
  chart: "The numbers moved.",
  change: "A change worth a look.",
  route: "A goblin chose a route.",
};
const SHOW_PIECES = [
  (pictures) => ["picture", "the sign-in page with the new error state", { pictures: [pictures.login] }],
  (pictures) => ["pair", "the retry banner replaces the 502", { pictures: [pictures.before, pictures.after] }],
  () => ["chart", "the suite runs in 12 seconds", { widget: SUITE_CHART }],
  () => ["change", "refresh starts a minute early", { change: SESSION_CHANGE }],
  () => ["route", "kept the sessions table and added one column", {}],
  () => ["diagram", "how the parts connect", { widget: LOGIN_DIAGRAM }],
  (pictures) => ["picture", "the export dashboard", { pictures: [pictures.dashboard] }],
];

export function addCrew(fixture) {
  return CREW_NAMES.map((name, index) => {
    const chatId = `crew-${index}`;
    const isDone = DONE_CREW.includes(index);
    const turn = { id: `${chatId}-turn`, session_id: `${chatId}-session`, state: isDone ? "completed" : "running", text: `Work on ${CREW_QUESTS[index]}`, created_at_ms: 100 + index, updated_at_ms: 100 + index };
    const activity = isDone || index % 4 === 3 ? {} : { activity: { turn_id: turn.id, label: CREW_STEPS[index % CREW_STEPS.length], reported_at_ms: Date.now() } };
    fixture.chats.push({ id: chatId, name, title: CREW_QUESTS[index], kind: ["codex", "claude_code", "pi"][index % 3], cwd: "/projects/atlas", model: null, created_at_ms: 100 + index, updated_at_ms: Date.now(), turns: [turn], takeovers: [], ...activity });
    fixture.turnEvents.set(turn.id, [row(turn, 1, "message", `Working on ${CREW_QUESTS[index].toLowerCase()}.`)]);
    const kind = CREW_STAGES[index % CREW_STAGES.length];
    fixture.tasks.push({
      id: `quest-${index}`,
      project_id: "atlas",
      title: CREW_QUESTS[index],
      state: isDone ? "ready" : "implementing",
      worktree: null,
      worktree_project_id: "atlas-worktree",
      steps: [{ id: kind, kind, state: isDone ? "completed" : "running", chat_id: chatId }],
      repairs_used: 0,
      repairs_by_signature: {},
      freshness_restarts: 0,
      cleanup: "retained",
      created_at_ms: 100 + index,
      updated_at_ms: 100 + index,
    });
    if (WAITING_CREW.includes(index)) {
      fixture.permissions.push({
        id: `${String(index).padStart(8, "0")}-2222-4222-8222-222222222222`,
        chat_id: chatId,
        turn_id: turn.id,
        title: `cargo test ${CREW_QUESTS[index].toLowerCase()}`,
        tool_kind: "execute",
        options: [{ index: 0, kind: "allow_once", label: "Run tests" }, { index: 1, kind: "reject_once", label: "Deny" }],
        created_at_ms: Date.now(),
        expires_at_ms: Date.now() + 300_000,
      });
    }
    return { chatId, name, quest: CREW_QUESTS[index], questId: `quest-${index}`, stage: kind };
  });
}

export function showRecord(member, seq, at, kind, caption, parts = {}) {
  return { seq, chat_id: member.chatId, quest_id: member.questId, stage: member.stage, goblin: member.name, origin: "goblin", kind, line: SHOW_LINES[kind], caption, pictures: [], widget: null, change: null, in_chat: true, created_at_ms: at, ...parts };
}

export function addShowsWork(fixture) {
  const ceo = addCeo(fixture);
  const crew = addCrew(fixture);
  serveShows(fixture);
  const pictures = {
    login: addShowPicture(fixture, SHOW_PICTURES["login-mockup.png"]),
    before: addShowPicture(fixture, SHOW_PICTURES["checkout-before.png"]),
    after: addShowPicture(fixture, SHOW_PICTURES["checkout-after.png"]),
    map: addShowPicture(fixture, SHOW_PICTURES["checkout-retry-map.png"]),
    dashboard: addShowPicture(fixture, SHOW_PICTURES["export-dashboard.jpg"]),
  };
  const ceoTurn = (id, at, text, reply) => {
    const turn = { id, session_id: "api-cleanup", state: "completed", text, created_at_ms: at, updated_at_ms: at };
    ceo.turns.push(turn);
    fixture.turnEvents.set(id, [row(turn, 1, "message", reply)]);
  };
  const wake = "Goblins wake notice. The controller wrote this report automatically.";
  ceoTurn("owner-login", 1000, "Fix the login timeout and the checkout retry, and show me how they look.", "Pip has the login fix and Rollo the checkout retry. I will show you their work as it lands.");
  ceoTurn("ceo-wake-a1", 2000, wake, "Pip finished the login fix and Moss is reviewing it.");
  ceoTurn("owner-export", 3000, "How is the export speed going?", "Fern made exports about three times faster. The numbers are below.");
  ceoTurn("ceo-wake-b2", 4000, wake, "Three quests finished and two are in review.");
  ceoTurn("ceo-wake-c3", 5000, wake, "The crew is busy on twenty quests.");
  ceoTurn("owner-map", 6000, "Show me how the checkout retry fits together.", "Rollo drew it, and Fern sent the export dashboard.");
  const [pip, moss, fern, , rollo] = crew;
  const records = fixture.shows.records;
  const add = (member, at, kind, caption, parts) => records.push(showRecord(member, records.length + 1, at, kind, caption, parts));
  const run = (start, count, offset, isInChat = () => true) => {
    for (let index = 0; index < count; index++) {
      const member = crew[(index * 3 + offset) % crew.length];
      const [kind, caption, parts] = SHOW_PIECES[(index + offset) % SHOW_PIECES.length](pictures);
      add(member, start + index * 10, kind, `${member.quest}: ${caption}`, { ...parts, in_chat: isInChat(index) });
    }
  };
  add(pip, 1100, "picture", "The sign-in page with the new error state", { pictures: [pictures.login] });
  add(moss, 1110, "route", "Kept the sessions table and added one column instead of a new table", {});
  run(2100, 6, 1);
  add(rollo, 3100, "pair", "The retry banner replaces the 502 on checkout", { pictures: [pictures.before, pictures.after] });
  add(fern, 3110, "chart", "The suite now runs in 12 seconds", { widget: SUITE_CHART });
  add(pip, 3120, "change", "Refresh now starts a minute before the token expires", { change: SESSION_CHANGE });
  run(4100, 14, 4, (index) => index !== 5);
  run(5100, 12, 7, (index) => index !== 2);
  add(rollo, 6100, "diagram", "How a failed charge now reaches support", { pictures: [pictures.map] });
  add(pip, 6110, "diagram", "The login refresh, drawn from the code", { widget: LOGIN_DIAGRAM });
  add(fern, 6120, "picture", "The export dashboard after streaming the rows", { pictures: [pictures.dashboard] });
  return { ceo, crew, records, pictures };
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
  shows: (fixture) => {
    addShowsWork(fixture);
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
