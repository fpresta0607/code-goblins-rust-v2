import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { FEATURES } from "../src/feature-map.ts";
import GIT_HOSTING from "../src/gallery/git-hosting.json" with { type: "json" };
import PINNED_TRAIN from "../src/gallery/merge-train.json" with { type: "json" };
import { THEME_STORAGE_KEY } from "../src/theme.ts";
import { addShowPicture, addSitePicture, awayStretch, createFixtureController, DECISION_MODEL, fixtureTab, isUnservedRoute, modelCard, origin, phoneDevice, plainPng, QUEST_ROUTE, SAMPLE_SITE_PICTURE, sampleAwayReport, serveDecisionModel, servePhone, serveShows, serveSites } from "./fixture-controller.mjs";
import { budgetCard, elicitationCard, keyCard, POSSIBLE_MERGE_REMOVAL, serveOwnerCards, signInCard, spendCard } from "./fixture-controller.mjs";
import { createSetup } from "./fixture-controller.mjs";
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
export const WORKSHOP_OPENED_AT = Date.UTC(2026, 11, 8, 21, 40);
export const CEO_STEP = "Reading the login tests";

const row = (turn, seq, kind, text = null, data = {}, at = 0) => ({ seq, turn_id: turn.id, kind, text, data, created_at_ms: at });

function addCeo(fixture) {
  const turn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
  const chat = { id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [turn], takeovers: [] };
  fixture.chats.push(chat);
  fixture.ceoFixture = { project_id: "atlas", chat_id: chat.id };
  fixture.turnEvents.set(turn.id, [row(turn, 1, "message", "The workshop is open.", {}, WORKSHOP_OPENED_AT)]);
  return chat;
}

function addCeoAtWork(fixture) {
  const chat = addCeo(fixture);
  const turn = { id: "ceo-turn", session_id: "api-cleanup", state: "running", text: "Fix the failing login tests on atlas.", created_at_ms: 2, updated_at_ms: 2 };
  chat.turns.push(turn);
  chat.activity = { turn_id: turn.id, label: CEO_STEP, reported_at_ms: WORKSHOP_OPENED_AT };
  fixture.turnEvents.set(turn.id, [
    row(turn, 1, "text_delta", "On it. Pip has the fix and Moss will check the patch.", {}, WORKSHOP_OPENED_AT),
    row(turn, 2, "tool_start", null, { id: "t1", kind: "read", name: "Read tests/login.rs" }, WORKSHOP_OPENED_AT + 1000),
  ]);
  return turn;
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

export const HELD_REASON = "held before its next step: its edits in src/auth/session.rs meet those of Login timeout fix, and the CEO decides which continues";
export const CYCLE_REFUSAL = "deciding this would leave three quests each waiting on the next";
export const OVERLAPS_OBSERVED_AT = Date.UTC(2026, 11, 9, 9, 45);

const rangesOf = (...ranges) => ranges.map(([first_line, line_count]) => ({ first_line, line_count }));
const touched = (task_id, ...ranges) => ({ task_id, whole_file: ranges.length === 0, lines: rangesOf(...ranges) });
const changed = (path, ...ranges) => ({ path, whole_file: ranges.length === 0, lines: rangesOf(...ranges) });

function overlapOf(id, path, first, second, decision = null) {
  return { id, project_id: "atlas", path, quests: [first, second], margin_lines: 3, detected_at_ms: OVERLAPS_OBSERVED_AT, decision };
}

export function editsRecord(task_id, parts) {
  return { task_id, observed_at_ms: OVERLAPS_OBSERVED_AT, observed_by_chat_id: null, is_incomplete: false, incomplete_reason: null, files: [], reported: [], overlaps: [], ...parts };
}

export function addOverlaps(fixture) {
  addQuest(fixture);
  const chat = (id, name, state) => ({
    id,
    name,
    title: id,
    kind: "codex",
    cwd: "/projects/atlas",
    model: null,
    created_at_ms: 1,
    updated_at_ms: Date.now(),
    turns: [{ id: `${id}-turn`, session_id: `${id}-session`, state, text: "", created_at_ms: 1, updated_at_ms: 1 }],
    takeovers: [],
  });
  fixture.chats.push(chat("wren-chat", "Wren", "completed"), chat("bramble-chat", "Bramble", "running"));
  const task = (id, title, parts) => ({ ...fixture.tasks[0], id, title, state: "implementing", worktree_project_id: `task-${id}`, created_at_ms: 1, updated_at_ms: 1, ...parts });
  fixture.tasks.push(
    task("remember-me", "Remember me", {
      created_at_ms: 8,
      waiting_reason: HELD_REASON,
      steps: [
        { id: "plan", kind: "plan", state: "completed", chat_id: "wren-chat" },
        { id: "build", kind: "implement", state: "completed", chat_id: "wren-chat" },
      ],
    }),
    task("token-cleanup", "Token cleanup", { created_at_ms: 7, steps: [{ id: "build", kind: "implement", state: "running", chat_id: "bramble-chat" }] }),
  );
  const node = (task_id, title, phase, parts) => ({ id: task_id, task_id, project_id: "atlas", title, priority: 0, depends_on: [], phase, task_state: null, reason: null, ...parts });
  fixture.plans.push({
    id: "plan-auth",
    title: "Sign-in work",
    max_active: 2,
    deadline_ms: null,
    total_runs: 1,
    stopped: false,
    runs: [
      {
        number: 1,
        due_at_ms: 0,
        completed_at_ms: null,
        nodes: [
          node("login-fix", "Login timeout fix", "linked", { assignment: { choice: "new", reason: "No running quest touches the session code" } }),
          node("remember-me", "Remember me", "linked", { assignment: { choice: "new", reason: "Remember me starts from the sign-in form" } }),
          node("token-cleanup", "Token cleanup", "linked"),
          node("session-banner", "Session expiry banner", "pending", {
            assignment: { choice: "queue", behind: "login-fix", reason: "The banner reads the timeout the fix is changing" },
            waits_for: "login-fix",
            reason: 'waiting for quest login-fix "Login timeout fix": it claims "src/auth", which overlaps this work\'s claim "src"',
          }),
          node("expired-test", "Cover the expired case", "pending", {
            assignment: { choice: "join", behind: "login-fix", reason: "Pip already has the session open, and the test belongs with the fix" },
            waits_for: "login-fix",
            reason: "waiting for the next safe boundary of quest login-fix",
          }),
        ],
      },
    ],
  });
  const session = overlapOf("overlap-session", "src/auth/session.rs", touched("login-fix", [40, 13], [88, 1]), touched("remember-me", [44, 17]));
  const refresh = overlapOf("overlap-refresh", "src/auth/refresh.rs", touched("login-fix"), touched("remember-me", [12, 0]), {
    continues: "login-fix",
    decided_by: "ceo",
    reason: "The timeout fix is nearly reviewed, and Remember me can start again from it",
    decided_at_ms: OVERLAPS_OBSERVED_AT,
  });
  const tokens = overlapOf("overlap-tokens", "src/auth/tokens.rs", touched("login-fix", [7, 1]), touched("token-cleanup", [1, 30]), {
    continues: "token-cleanup",
    decided_by: "owner",
    reason: "Token cleanup removes the code both quests touch",
    decided_at_ms: OVERLAPS_OBSERVED_AT,
  });
  const schema = overlapOf("overlap-schema", "src/auth/schema.rs", touched("token-cleanup", [5, 5]), touched("remember-me", [8, 1]));
  fixture.edits.set(
    "login-fix",
    editsRecord("login-fix", {
      observed_by_chat_id: "pip-chat",
      files: [changed("src/auth/session.rs", [40, 13], [88, 1]), changed("src/auth/refresh.rs"), changed("tests/login.spec.ts", [10, 5], [31, 0]), changed("src/auth/tokens.rs", [7, 1])],
      reported: [
        { path: "src/auth/session.rs", chat_id: "pip-chat", reported_at_ms: OVERLAPS_OBSERVED_AT },
        { path: "docs/auth.md", chat_id: "pip-chat", reported_at_ms: OVERLAPS_OBSERVED_AT },
      ],
      overlaps: [session, refresh, tokens],
    }),
  );
  fixture.edits.set(
    "remember-me",
    editsRecord("remember-me", {
      is_incomplete: true,
      incomplete_reason: "more files changed than the engine records",
      files: [changed("src/auth/session.rs", [44, 17]), changed("src/auth/refresh.rs", [12, 0]), changed("src/auth/schema.rs", [8, 1])],
      overlaps: [session, refresh, schema],
    }),
  );
  fixture.edits.set("token-cleanup", editsRecord("token-cleanup", { files: [changed("src/auth/tokens.rs", [1, 30]), changed("src/auth/schema.rs", [5, 5])], overlaps: [tokens, schema] }));
  fixture.overlapRefusals.set("overlap-schema", CYCLE_REFUSAL);
}

export const ROUTED_QUESTS = { changed: "Login timeout fix", notAsked: "Remember me", agreed: "Token cleanup", unrouted: "Session expiry banner" };

export function routeOf(taskId) {
  const route = structuredClone(QUEST_ROUTE);
  return { ...route, decision: { ...route.decision, item: taskId, task_id: taskId } };
}

export function proposedCard(settings, id = "card-widen", revision = settings.revision) {
  const priced = settings.choices.find((choice) => choice.is_over_ceiling && choice.input_price !== undefined);
  const changes = { model_id: priced.id, daily_cap: 100, project_ids: settings.projects.map((project) => project.id) };
  const projects = settings.projects.map((project) => project.name).join(", ");
  const text = `The CEO proposes that the decision model ask ${priced.name} at ${priced.input_price} in and ${priced.output_price} out per million tokens, make at most 100 calls in any 24 hours, send briefs from ${projects}.`;
  return modelCard(id, revision, text, changes);
}

export function addDecisionModel(fixture) {
  addQuest(fixture);
  const task = (id, title) => ({ ...fixture.tasks[0], id, title, state: "implementing", worktree_project_id: `task-${id}`, created_at_ms: 1, updated_at_ms: 1, steps: [{ id: "build", kind: "implement", state: "running", chat_id: "pip-chat" }] });
  fixture.tasks.push(task("remember-me", ROUTED_QUESTS.notAsked), task("token-cleanup", ROUTED_QUESTS.agreed), task("session-banner", ROUTED_QUESTS.unrouted));
  const [planStage] = QUEST_ROUTE.stages;
  const [rulesRaise] = QUEST_ROUTE.tier_raises;
  const { at_ms, model, cost } = QUEST_ROUTE.decision;
  const classed = (taskId, class_by, decision) => ({
    class: "build",
    class_by,
    rules_class: "build",
    decision: { use: "kind", item: taskId, task_id: taskId, project_id: "atlas", at_ms, rules_class: "build", class: "build", ...decision },
    stages: [planStage],
    tier: "standard",
    tier_raises: [rulesRaise],
  });
  const notAsked = classed("remember-me", "rules", { call_id: 44, model: null, outcome: "not_asked", reason: "off" });
  const agreed = classed("token-cleanup", "decision_model", { call_id: 45, model, outcome: "answered", proposed: "build", confidence: 0.93, reason: "answered", effect: "same", cost, cost_source: "reported_tokens" });
  const settings = structuredClone(DECISION_MODEL);
  return serveDecisionModel(fixture, {
    settings,
    cards: [proposedCard(settings)],
    routes: new Map([
      ["login-fix", routeOf("login-fix")],
      ["remember-me", notAsked],
      ["token-cleanup", agreed],
    ]),
  });
}

export function addUnpricedDecisionModel(fixture) {
  const settings = structuredClone(DECISION_MODEL);
  const unpriced = settings.choices.find((choice) => choice.input_price === undefined);
  const { last_failure: _failure, ...rest } = settings;
  return serveDecisionModel(fixture, {
    settings: {
      ...rest,
      enabled: false,
      state: "off",
      model: { ...unpriced, is_owner_choice: true },
      choices: settings.choices.map((choice) => ({ ...choice, is_owner_choice: choice.id === unpriced.id })),
      window: { calls: 0, uncertain: 0, is_spend_bounded: false },
    },
    decisions: [],
  });
}

export const TRAIN_RETRY_NOTE = "the host did not answer";
export const TRAIN_DEADLINE_FROM_NOW_MS = 3 * 60 * 60_000;
export const TRAIN_HOLD_REASON = "the release is frozen until the demo ends";

export function addMergeTrain(fixture) {
  addQuest(fixture);
  const quest = (id, project_id, title) => ({ ...fixture.tasks[0], id, project_id, title, state: "ready", worktree_project_id: `task-${id}`, steps: [{ id: "review", kind: "review", state: "completed", chat_id: "moss-chat" }], created_at_ms: 2, updated_at_ms: 2 });
  fixture.tasks.push(
    quest("avatar", "atlas", "Avatar upload"),
    quest("export", "atlas", "Export speed"),
    quest("sign-in", "atlas", "Sign-in session expiry"),
    quest("search", "atlas", "Search ranking"),
    quest("docs", "atlas", "Docs update"),
    quest("palette", "studio", "Palette contrast"),
    quest("theme", "studio", "Theme switch"),
  );
  const landing = (id, position, task_id, title, state, parts = {}) => ({ id, position, task_id, title, state, lander: "ceo", head: null, reason: null, note: null, deadline_ms: null, pull_request_url: null, checks: "pending", ...parts });
  const atlas = structuredClone(PINNED_TRAIN);
  atlas.entries.unshift(landing("land-avatar", 2, "avatar", "Avatar upload", "removed", { head: "5e".repeat(20), reason: POSSIBLE_MERGE_REMOVAL }));
  const studio = {
    project_id: "studio",
    hold: null,
    entries: [
      landing("land-palette", 1, "palette", "Palette contrast", "verifying", { head: "6f".repeat(20), note: TRAIN_RETRY_NOTE, deadline_ms: Date.now() + TRAIN_DEADLINE_FROM_NOW_MS }),
      landing("land-theme", 2, "theme", "Theme switch", "queued"),
    ],
    open_not_listed: 0,
  };
  fixture.trains = new Map([
    ["atlas", atlas],
    ["studio", studio],
  ]);
  fixture.possibleMerges.add("land-search");
}

export const PULL_REQUEST_DIFF = [
  "diff --git a/src/export.rs b/src/export.rs",
  "--- a/src/export.rs",
  "+++ b/src/export.rs",
  "@@ -10,3 +10,5 @@ pub fn export(rows: &[Row]) -> Result<()> {",
  "     let mut out = File::create(path)?;",
  "-    out.write_all(&render(rows))?;",
  "+    for chunk in rows.chunks(CHUNK_ROWS) {",
  "+        out.write_all(&render(chunk))?;",
  "+    }",
  "     Ok(())",
  "",
].join("\n");

export function pullRequestPage(row, parts = {}) {
  return {
    page: {
      row,
      body: "Streams the export in chunks, so a file over a gigabyte no longer holds the whole response in memory.\n\n- Writes each chunk as it is rendered\n- Keeps the file format unchanged",
      head: "4f".repeat(20),
      checks: [
        { name: "test", result: "passed", url: "https://github.com/acme/atlas/actions/runs/10" },
        { name: "lint", result: "passed", url: null },
        { name: "deploy preview", result: "pending", url: null },
      ],
      comments: [{ author: "outside-dev", body: "Tried it on the 2 GB sample and it finishes.", created_at: "2026-12-09T11:20:00Z", url: "https://github.com/acme/atlas/pull/48#issuecomment-1" }],
      diff: PULL_REQUEST_DIFF,
      ...parts,
    },
    fetched_at_ms: GIT_HOSTING.fetched_at_ms,
    error: null,
  };
}

export function addGitHosting(fixture) {
  const listing = structuredClone(GIT_HOSTING);
  fixture.gitHosting = { listing, afterRefresh: null, refreshes: 0, routeFailures: new Map(), pages: new Map([["atlas/48", pullRequestPage(listing.pull_requests[0])]]) };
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

const A2UI_VERSION = "v0.9.1";
const QUEST_CATALOG_ID = "https://codegoblins.local/a2ui/quest/v0_9_1";
const BASIC_CATALOG_ID = "https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json";
const surface = (surfaceId, catalogId, components) =>
  [
    { version: A2UI_VERSION, createSurface: { surfaceId, catalogId } },
    { version: A2UI_VERSION, updateComponents: { surfaceId, components } },
  ]
    .map((message) => JSON.stringify(message))
    .join("\n");
const fence = (label, body) => `\`\`\`${label}\n${body}\n\`\`\``;
const pictureWidget = (title, path, bytes) => ({ version: 1, kind: "image", title, path, sha256: createHash("sha256").update(bytes).digest("hex") });

export const ARTIFACT_PICTURES = { tall: plainPng(120, 900), wide: readFileSync(new URL("../src/gallery/sample-page.jpg", import.meta.url)) };
export const RELEASE_PANEL = surface("release", QUEST_CATALOG_ID, [
  { id: "root", component: "QuestPanel", title: "Release checklist", child: "steps" },
  { id: "steps", component: "Column", children: ["built", "tested", "signed"] },
  { id: "built", component: "Text", text: "The installer builds on all three systems." },
  { id: "tested", component: "Text", text: "Login and checkout suites pass." },
  { id: "signed", component: "Text", text: "Signing waits for the release key." },
]);
export const LAYOUT_PANEL = surface("layout", BASIC_CATALOG_ID, [
  { id: "root", component: "Column", children: ["heading", "row"] },
  { id: "heading", component: "Text", variant: "h3", text: "Two ways to lay out checkout" },
  { id: "row", component: "Row", children: ["left", "right"] },
  { id: "left", component: "Text", text: "One page with every step." },
  { id: "right", component: "Text", text: "Three short pages." },
]);
export const SKETCH = {
  version: 1,
  kind: "drawing",
  title: "Retry banner sketch",
  strokes: [
    { tone: "muted", points: [{ x: 6, y: 18 }, { x: 94, y: 18 }, { x: 94, y: 82 }, { x: 6, y: 82 }, { x: 6, y: 18 }] },
    { tone: "accent", points: [{ x: 16, y: 34 }, { x: 84, y: 34 }] },
    { tone: "warning", points: [{ x: 16, y: 58 }, { x: 52, y: 58 }, { x: 52, y: 70 }, { x: 16, y: 70 }, { x: 16, y: 58 }] },
  ],
};
const ROUTE_DIAGRAM = {
  version: 1,
  kind: "diagram",
  title: "Checkout retry",
  nodes: [
    { id: "cart", label: "Cart", x: 0, y: 0 },
    { id: "charge", label: "Charge", x: 50, y: 0 },
    { id: "retry", label: "Retry table", x: 50, y: 100 },
  ],
  edges: [
    { from: "cart", to: "charge" },
    { from: "charge", to: "retry" },
  ],
};
const SUITE_TABLE = { version: 1, kind: "table", title: "Suite times", columns: ["Suite", "Before", "After"], rows: [["Login", "41 s", "12 s"], ["Checkout", "30 s", "9 s"]] };
export const REPORT_LINK = { type: "resource_link", uri: "file:///projects/atlas/docs/report.md", name: "report.md", title: "Release report" };

function addArtifactFiles(fixture) {
  addProjectFiles(fixture);
  fixture.pictures.set("docs/tall.png", ARTIFACT_PICTURES.tall);
  fixture.pictures.set("docs/checkout.jpg", ARTIFACT_PICTURES.wide);
  fixture.fileContents.set("docs/report.md", "# Release report\n\nEvery suite passes.\n");
  fixture.projectFiles.get("atlas").push("docs/tall.png", "docs/checkout.jpg", "docs/report.md");
}

export function addArtifactsToStream(fixture, turnId) {
  addArtifactFiles(fixture);
  const message = [
    "Here is what the crew made today.",
    fence("goblin-ui", JSON.stringify(pictureWidget("Checkout as it looks now", "docs/checkout.jpg", ARTIFACT_PICTURES.wide))),
    fence("goblin-ui", JSON.stringify(pictureWidget("The settings page, top to bottom", "docs/tall.png", ARTIFACT_PICTURES.tall))),
    "How a failed charge travels:",
    fence("goblin-ui", JSON.stringify(ROUTE_DIAGRAM)),
    fence("goblin-ui", JSON.stringify(SKETCH)),
    fence("goblin-ui", JSON.stringify(SUITE_CHART)),
    fence("goblin-ui", JSON.stringify(SUITE_TABLE)),
    fence("a2ui", RELEASE_PANEL),
    fence("a2ui", LAYOUT_PANEL),
    "The full report is in the project.",
  ].join("\n\n");
  const events = fixture.turnEvents.get(turnId);
  const at = events.at(-1).created_at_ms;
  events.push(
    row({ id: turnId }, events.length + 1, "message", message, {}, at),
    row({ id: turnId }, events.length + 2, "message_content", null, { block: REPORT_LINK }, at),
  );
}

export function addEvidenceToQuestion(fixture) {
  addArtifactFiles(fixture);
  fixture.question.answer = null;
  fixture.question.prompt = [
    "Which retry banner should ship?",
    "- The sketch is the one Rollo prefers.",
    fence("goblin-ui", JSON.stringify(SKETCH)),
    fence("goblin-ui", JSON.stringify(pictureWidget("Checkout as it looks now", "docs/checkout.jpg", ARTIFACT_PICTURES.wide))),
    fence("a2ui", RELEASE_PANEL),
    fence("goblin-ui", '{"version":1,"kind":"html","title":"Page","body":"<b>bold</b>"}'),
  ].join("\n\n");
}

const PIP_CLICKING = { who: "goblin", chat_id: "pip-chat", tool: "browser_click", refused: 0 };
export const SITES_SCANNED_AT = Date.UTC(2026, 11, 9, 10, 45);

export function atlasBrowser() {
  return {
    siteOrigins: ["http://localhost:3000"],
    startedBy: "pip-chat",
    tabs: [
      fixtureTab({ id: "pip-1", owner: "goblin", chat_id: "pip-chat", title: "Sign in", addresses: ["http://localhost:3000/login"], driver: PIP_CLICKING }),
      fixtureTab({ id: "you-1", owner: "you", title: "Vite app", addresses: ["http://localhost:3000/", "http://127.0.0.1:5173/"] }),
    ],
    shown: "pip-1",
    grantsControl: true,
    closeReason: null,
  };
}

export function addSites(fixture) {
  serveSites(fixture);
  const picture = addSitePicture(fixture, SAMPLE_SITE_PICTURE);
  fixture.sites.list = {
    scanned_at_ms: SITES_SCANNED_AT,
    truncated: false,
    sites: [
      {
        id: "maple",
        project_id: "atlas",
        quest_id: "login-quest",
        address: "http://localhost:3000/",
        name: "Maple Lane Bakery",
        name_from: "profile",
        started_by: { kind: "goblin", id: "pip-chat" },
        goblins: ["pip-chat"],
        answers: true,
        checked_at_ms: SITES_SCANNED_AT,
        picture: { ...picture, taken_at_ms: SITES_SCANNED_AT - 300_000 },
      },
      {
        id: "studio-4100",
        project_id: "studio",
        address: "http://localhost:4100/",
        name_from: null,
        started_by: { kind: "terminal", id: "studio-terminal" },
        goblins: [],
        answers: false,
        checked_at_ms: SITES_SCANNED_AT - 120_000,
        picture: { ...picture, taken_at_ms: SITES_SCANNED_AT - 900_000 },
      },
    ],
  };
}

export function addBrowsers(fixture) {
  fixture.projects.push({ id: "shop", name: "Shop", cwd: "/projects/shop", created_at_ms: 0 });
  fixture.browsers = new Map([
    ["atlas", atlasBrowser()],
    [
      "shop",
      {
        siteOrigins: [],
        startedBy: null,
        tabs: [fixtureTab({ id: "you-1", owner: "you", title: "Shop", addresses: ["http://localhost:4000/"] })],
        shown: "you-1",
        grantsControl: true,
        closeReason: "the goblin's session ended",
      },
    ],
  ]);
  addSites(fixture);
}

export function addPhones(fixture) {
  const day = 24 * 60 * 60_000;
  const at = Date.now();
  return servePhone(fixture, {
    devices: [
      phoneDevice("phone-1", "Pocket phone"),
      phoneDevice("phone-2", "Work phone", { push: false, last_seen_at_ms: null, created_at_ms: at - 3 * day }),
      phoneDevice("phone-3", "Old phone", { status: "revoked", push: false, last_seen_at_ms: at - 2 * day, created_at_ms: at - 20 * day }),
      phoneDevice("phone-4", "Travel phone", { status: "expired", push: false, last_seen_at_ms: at - 31 * day, created_at_ms: at - 60 * day }),
    ],
  });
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
  ["login-mockup.png", "checkout-before.png", "checkout-after.jpg"].map((name) => [name, readFileSync(new URL(`../src/assets/shows/${name}`, import.meta.url))]),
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
const STAGE_NAMES = { plan: "Plan", implement: "Build", review: "Review", verify: "Test", finish: "Finish" };
const CREW_STAGES = ["implement", "review", "verify", "plan", "implement", "finish", "implement"];
const CREW_STEPS = ["Running cargo test login", "Reading src/auth/session.rs", "Comparing the checkout screenshots", "Writing the retry queue", "Searching for slow exports"];
export const WAITING_CREW = [3, 9, 15];
const DONE_CREW = [6, 13];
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
const RETRY_DIAGRAM = {
  version: 1,
  kind: "diagram",
  title: "Checkout retry",
  nodes: [
    { id: "cart", label: "Cart", x: 0, y: 0 },
    { id: "charge", label: "Charge", x: 50, y: 0 },
    { id: "receipt", label: "Receipt", x: 100, y: 0 },
    { id: "retry", label: "Retry table", x: 50, y: 100 },
    { id: "support", label: "Support", x: 100, y: 100 },
  ],
  edges: [
    { from: "cart", to: "charge" },
    { from: "charge", to: "receipt" },
    { from: "charge", to: "retry" },
    { from: "retry", to: "support" },
  ],
};
const RESTART_DIAGRAM = {
  version: 1,
  kind: "diagram",
  title: "Retry table",
  nodes: [
    { id: "charge", label: "Failed charge", x: 0, y: 0 },
    { id: "table", label: "Retry table on disk", x: 50, y: 0 },
    { id: "retry", label: "Try again", x: 100, y: 0 },
    { id: "restart", label: "Server restart", x: 50, y: 100 },
  ],
  edges: [
    { from: "charge", to: "table" },
    { from: "table", to: "retry" },
    { from: "restart", to: "table" },
  ],
};
export const RETRY_EXPLAIN = {
  title: "Why the retry table must survive a restart",
  body: "A retry table is a list the app keeps of payments that failed and should be tried again. It used to live only in the server's memory, so a restart wiped it and those customers were never charged or told.\nNow it is saved on disk, so a restart only pauses the retries. For you this means no order is silently lost after a deploy.",
};
const SESSION_EXPLAIN = {
  title: "What a session refresh is",
  body: "A session is the app remembering that you signed in. It ends after an hour to keep your account safe. A refresh quietly gets a new one before the old one runs out, so nobody is sent back to the sign-in page in the middle of their work. The bug was that the refresh started only after the session had already ended.",
};
const PROGRESS_STEPS = [
  { steps_done: 1, steps_total: 5, happened: "The plan is written", next: "Build the change" },
  { steps_done: 2, steps_total: 5, happened: "The change builds", next: "Run the unit tests" },
  { steps_done: 3, steps_total: 5, happened: "Unit tests passed", next: "Review by Moss" },
  { steps_done: null, steps_total: null, happened: "Moved to review", next: "Moss reads the change" },
];
const SHOW_LINES = {
  picture: "Look at this, Overlord.",
  pair: "Before and after, fresh from the workshop.",
  diagram: "Here is how it fits together.",
  chart: "The numbers moved.",
  change: "A change worth a look.",
  route: "A goblin chose a route.",
  explain: "Here is the why, in plain words.",
  progress: "An update from the crew.",
};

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
    return { chatId, name, quest: CREW_QUESTS[index], questId: `quest-${index}`, stage: STAGE_NAMES[kind] };
  });
}

export function showRecord(member, seq, at, kind, caption, parts = {}) {
  return { seq, chat_id: member.chatId, quest_id: member.questId, stage: member.stage, goblin: member.name, origin: "goblin", kind, line: SHOW_LINES[kind], caption, pictures: [], widget: null, change: null, explain: null, progress: null, in_chat: true, created_at_ms: at, ...parts };
}

function progressRecord(member, seq, at, step) {
  return showRecord(member, seq, at, "progress", null, { origin: "progress", stage: step.steps_done === null ? "Review" : member.stage, progress: step, in_chat: false });
}

export const CEO_LINES = {
  pair: "Rollo fixed checkout. Where customers used to hit a 502 they now see the retry banner, and their cart is kept.",
  route: "Moss kept the sessions table and added one column. A new table would have meant a migration on every install.",
  chart: "Fern cut the test suite from 41 to 12 seconds, so every goblin hears back three times sooner.",
  diagram: "Here is the retry Rollo built. A failed charge now waits in a table and reaches support instead of vanishing.",
  explain: "Rollo wrote down why the retry table lives on disk, because it decides whether a deploy can lose an order.",
};

export function addShowsWork(fixture) {
  const ceo = addCeo(fixture);
  const crew = addCrew(fixture);
  serveShows(fixture);
  const pictures = {
    login: addShowPicture(fixture, SHOW_PICTURES["login-mockup.png"]),
    before: addShowPicture(fixture, SHOW_PICTURES["checkout-before.png"]),
    after: addShowPicture(fixture, SHOW_PICTURES["checkout-after.jpg"]),
  };
  const ceoTurn = (id, at, text, reply) => {
    const turn = { id, session_id: "api-cleanup", state: "completed", text, created_at_ms: at, updated_at_ms: at };
    ceo.turns.push(turn);
    fixture.turnEvents.set(id, [row(turn, 1, "message", reply)]);
  };
  const wake = "Goblins wake notice. The controller wrote this report automatically.";
  ceoTurn("owner-login", 1000, "Fix the login timeout and the checkout retry, and show me how they look.", "Pip has the login fix and Rollo the checkout retry. I will show you what matters as it lands.");
  ceoTurn("ceo-wake-a1", 2000, wake, "Pip finished the login fix and Moss is reviewing it. Nothing needs you yet.");
  ceoTurn("owner-export", 3000, "How is the export speed going?", "Fern made the test suite and the exports about three times faster.");
  ceoTurn("ceo-wake-b2", 4000, wake, "Three quests finished and two are in review.");
  ceoTurn("ceo-wake-c3", 5000, wake, "The crew is busy on twenty quests and every square in the Crew tile shows where each one stands.");
  ceoTurn("owner-map", 6000, "Show me how the checkout retry fits together.", "Rollo drew it and explained why the retry table matters.");
  const [pip, moss, fern, , rollo] = crew;
  const records = fixture.shows.records;
  const add = (record) => records.push({ ...record, seq: records.length + 1 });
  const offChat = { in_chat: false };
  add(showRecord(pip, 0, 1050, "picture", "The sign-in page with the new error state", { pictures: [pictures.login], ...offChat }));
  add(showRecord(rollo, 0, 1100, "pair", "The retry banner replaces the 502 on checkout", { pictures: [pictures.before, pictures.after], line: CEO_LINES.pair }));
  add(showRecord(moss, 0, 2100, "route", "Kept the sessions table and added one column instead of a new table", { line: CEO_LINES.route }));
  PROGRESS_STEPS.forEach((step, index) => add(progressRecord(moss, 0, 2110 + index * 10, step)));
  add(showRecord(pip, 0, 2150, "change", "Refresh now starts a minute before the token expires", { change: SESSION_CHANGE, ...offChat }));
  add(showRecord(fern, 0, 3100, "chart", "The suite now runs in 12 seconds", { widget: SUITE_CHART, line: CEO_LINES.chart }));
  add(showRecord(pip, 0, 3120, "explain", "So the login bug makes sense", { explain: SESSION_EXPLAIN, ...offChat }));
  const busy = crew.filter((_, index) => index > 4);
  for (let index = 0; index < 30; index++) {
    add(progressRecord(busy[(index * 7) % busy.length], 0, 4100 + index * 10, PROGRESS_STEPS[index % PROGRESS_STEPS.length]));
  }
  for (let index = 0; index < 4; index++) {
    const member = busy[index * 4 + 2];
    add(showRecord(member, 0, 5100 + index * 10, "picture", `${member.quest}: the page as it looks now`, { pictures: [[pictures.login, pictures.before, pictures.after][index % 3]], ...offChat }));
  }
  add(showRecord(rollo, 0, 6100, "diagram", "How a failed charge now reaches support", { widget: RETRY_DIAGRAM, line: CEO_LINES.diagram }));
  add(showRecord(rollo, 0, 6120, "explain", "Why I kept the retry table on disk", { explain: RETRY_EXPLAIN, widget: RESTART_DIAGRAM, line: CEO_LINES.explain }));
  return { ceo, crew, records, pictures };
}

export const SIGN_IN_LINK = "https://login.example.test/device?code=WXYZ-1234";
export const SIGN_IN_REASON = "the code expired";
const SIGN_IN_METHODS = [
  { id: "device-login", name: "Device code", description: "a login page and a code", kind: "terminal", arguments: ["login", "--device"], environment_names: [] },
  { id: "api-key", name: "API key", description: null, kind: "agent", arguments: [], environment_names: ["PROVIDER_API_KEY"] },
];

export function startLogin(fixture, agent, methodId) {
  const session_id = `agent-sign-in-${agent.id}`;
  agent.sign_in = { session_id, method_id: methodId, started_at_ms: Date.now() };
  fixture.sessions.push({ ...fixture.sessions[0], id: session_id, cwd: `/state/agents/${agent.id}/home`, address: `terminal-${session_id}`, created_at_ms: Date.now() });
  fixture.signInLinks.set(agent.id, { url: SIGN_IN_LINK, at_ms: Date.now() });
  return { sign_in: { outcome: "terminal_started", method_id: methodId, session_id }, methods: SIGN_IN_METHODS };
}

export function addSigningInAgents(fixture) {
  const waiting = (id, name, version) => ({ id, name, version, state: "needs_sign_in", reason: null, sign_in: null });
  fixture.agents = {
    agents: [
      { id: "claude-code", name: "Claude Code", version: "2.1.228", state: "ready", reason: null, sign_in: null },
      waiting("codex", "Codex", "0.147.0"),
      waiting("gemini", "Gemini CLI", "0.9.1"),
      waiting("pi", "Pi", "1.4.0"),
      waiting("lantern", "Lantern", "0.4.1"),
    ],
    available: [],
  };
  fixture.signInLinks = new Map();
  fixture.answerSignIn = (agent, body) => {
    if (agent.id === "codex" || body.method_id === "device-login") return startLogin(fixture, agent, "device-login");
    if (agent.id === "gemini" && body.method_id === undefined) return { sign_in: { outcome: "choose_method", method_id: null, session_id: null }, methods: SIGN_IN_METHODS };
    if (agent.id === "pi") {
      agent.reason = { category: "needs_sign_in", message: SIGN_IN_REASON, retry_at_ms: null, at_ms: Date.now() };
      return { sign_in: { outcome: "not_signed_in", method_id: "api-key", session_id: null }, methods: SIGN_IN_METHODS };
    }
    agent.state = "ready";
    return { sign_in: { outcome: "signed_in", method_id: body.method_id ?? "api-key", session_id: null }, methods: SIGN_IN_METHODS };
  };
}

function addFirstRunAgents(fixture) {
  const offered = (id, name) => ({ id, name, version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null });
  fixture.agents = {
    agents: [
      { id: "claude-code", name: "Claude Code", version: "2.1.228", state: "ready", reason: null, sign_in: null },
      { id: "codex", name: "Codex", version: "0.147.0", state: "needs_sign_in", reason: null, sign_in: null },
    ],
    available: [offered("pi-acp", "Pi"), offered("opencode", "OpenCode"), offered("goose", "goose"), offered("amp-acp", "Amp")],
  };
}

const FIXTURE_STATES = {
  "first-run": addFirstRunAgents,
  "first-run-new": (fixture) => {
    addFirstRunAgents(fixture);
    fixture.projects.length = 0;
  },
  "first-run-machine": (fixture) => {
    addFirstRunAgents(fixture);
    fixture.setup = createSetup();
  },
  "signing-in": addSigningInAgents,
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
  "ceo-working": addCeoAtWork,
  "waiting-review": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [{ kind: "review", id: "review-login", entry_id: "train-login", project_id: "atlas", task_id: "login", title: "Login tests", head: "b".repeat(40), gate_id: "verify-login", sha256: "a".repeat(64), created_at_ms: 1 }]);
  },
  "waiting-update": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [{ kind: "update_ready", id: "notice-update", name: "Fixture Agent", version: "1.2.0", created_at_ms: 2 }]);
  },
  "shipped": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [{ kind: "shipped", id: "notice-shipped", task_id: "search", title: "Search ranking", created_at_ms: 3 }]);
  },
  "ceo-stopped": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [{ kind: "ceo_stopped", id: "notice-stopped", state: "failed", created_at_ms: 4 }]);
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
  overlaps: (fixture) => {
    addCeo(fixture);
    addOverlaps(fixture);
  },
  "merge-train": (fixture) => {
    addCeo(fixture);
    addMergeTrain(fixture);
  },
  "merge-train-away": (fixture) => {
    addCeo(fixture);
    addMergeTrain(fixture);
    fixture.away.turnOn();
  },
  "merge-train-updating": (fixture) => {
    addCeo(fixture);
    addMergeTrain(fixture);
    fixture.trains.delete("atlas");
    Object.assign(fixture.trains.get("studio").entries[0], { state: "updating", note: null });
  },
  "merge-train-held": (fixture) => {
    addCeo(fixture);
    addMergeTrain(fixture);
    fixture.trains.set("studio", { project_id: "studio", hold: { reason: TRAIN_HOLD_REASON, held_at_ms: WORKSHOP_OPENED_AT }, entries: [], open_not_listed: 0 });
  },
  "git-hosting": (fixture) => {
    addCeo(fixture);
    addMergeTrain(fixture);
    addGitHosting(fixture);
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
  artifacts: (fixture) => {
    addArtifactsToStream(fixture, addCeo(fixture).turns[0].id);
  },
  "waiting-evidence": (fixture) => {
    addCeo(fixture);
    addEvidenceToQuestion(fixture);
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
  shows: (fixture) => {
    addShowsWork(fixture);
  },
  "phone-not-set-up": (fixture) => {
    addCeo(fixture);
    servePhone(fixture, { origin: null });
  },
  "phone-running": (fixture) => {
    addCeo(fixture);
    addPhones(fixture);
  },
  "phone-not-running": (fixture) => {
    addCeo(fixture);
    addPhones(fixture).listener.running = false;
  },
  "new-version": (fixture) => {
    addCeo(fixture);
    fixture.whatsNewSeen = null;
  },
  "decision-model": (fixture) => {
    addCeo(fixture);
    addDecisionModel(fixture);
  },
  "decision-model-unpriced": (fixture) => {
    addCeo(fixture);
    addUnpricedDecisionModel(fixture);
  },
  "waiting-unreadable-card": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [elicitationCard("ask-unreadable", { kind: "field", title: "Sign-in code", receives: "Gemini CLI receives what you type" }, { message: `Enter${String.fromCharCode(0x2065)} the code` })]);
  },
  "waiting-elicitation": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [elicitationCard("ask-code", { kind: "field", title: "OpenRouter key for project Atlas", receives: "Gemini CLI receives what you type" })]);
  },
  "waiting-budget": (fixture) => {
    addCeo(fixture);
    fixture.tasks.push({
      id: "fix-parser",
      project_id: "atlas",
      title: "Fix the parser",
      state: "needs_attention",
      worktree: null,
      worktree_project_id: "task-fix-parser",
      steps: [{ id: "build", kind: "implement", state: "completed", chat_id: null }],
      repairs_used: 2,
      is_budget_spent: true,
      repairs_by_signature: {},
      freshness_restarts: 0,
      gate_id: null,
      verified_fingerprint: null,
      plan: null,
      review: null,
      cleanup: "retained",
      last_error: "The task stopped: its standard checking allows 2 automatic repairs and all of them are used, yet the last check still failed. Inspect the gate or review before making another code change.",
      created_at_ms: 9,
      updated_at_ms: 10,
    });
    serveOwnerCards(fixture, [budgetCard("budget-fix-parser")]);
  },
  "waiting-key": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [keyCard("key-hero", { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter" })]);
  },
  "waiting-spend": (fixture) => {
    addCeo(fixture);
    serveOwnerCards(fixture, [spendCard("spend-hero")]);
  },
  "waiting-sign-in": (fixture) => {
    addCeo(fixture);
    addSigningInAgents(fixture);
    serveOwnerCards(fixture, [signInCard("codex", "Codex", { cause: "expired", reason: "Your session expired, run the login first" })]);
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
    const field = page.getByRole("textbox", { name: step.field, exact: true });
    await field.fill("");
    await field.pressSequentially(step.text);
    if (step.isSent) await field.press("Enter");
    return;
  }
  if (step.kind === "attach") {
    const composer = page.getByRole("textbox", { name: step.field, exact: true }).locator("xpath=ancestor::*[@data-mode][1]");
    await composer.locator("input[type=file]").setInputFiles({ name: step.file, mimeType: "text/plain", buffer: Buffer.from(step.file) });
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
  if (step.kind === "type") return `typing ${step.text} into ${step.field}${step.isSent ? " and sending it" : ""}`;
  if (step.kind === "attach") return `attaching ${step.file} beside ${step.field}`;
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
