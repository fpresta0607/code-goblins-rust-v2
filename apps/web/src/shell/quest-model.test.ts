import test from "node:test";
import assert from "node:assert/strict";
import { GATE_FAILED, GATE_PASSED, GATE_RUNNING, QUEST_CHECKS, QUEST_PLAN } from "../gallery/quest-fixtures.ts";
import type { GateReceipt, QuestCheck, QuestChecks, QuestPlan } from "../settings-api.ts";
import type { Loadable } from "../ui/loadable.ts";
import type { QuestStageView } from "../ui/quests/quest-types.ts";
import type { Chat, Project, TaskRecord } from "../workspace-api";
import { nameOrRole, type CrewSources } from "./crew-model.ts";
import { questDetail, questGroups, questList } from "./quest-model.ts";

type Step = TaskRecord["steps"][number];

const task = (id: string, parts: Partial<TaskRecord> = {}): TaskRecord => ({
  id,
  project_id: "atlas",
  title: id,
  state: "reviewing",
  worktree: null,
  worktree_project_id: `task-${id}`,
  steps: [],
  repairs_used: 0,
  repairs_by_signature: {},
  freshness_restarts: 0,
  cleanup: "retained",
  created_at_ms: 0,
  updated_at_ms: 0,
  ...parts,
});

const LOGIN_STEPS: readonly Step[] = [
  { id: "plan", kind: "plan", state: "completed", chat_id: "planner-chat" },
  { id: "build", kind: "implement", state: "completed", chat_id: "pip-chat" },
  { id: "review", kind: "review", state: "running", chat_id: "moss-chat" },
  { id: "test", kind: "verify", state: "running", gate_id: "verify-1" },
];
const LOGIN = task("Login timeout fix", { steps: [...LOGIN_STEPS] });

const ready = <Data>(data: Data): Loadable<Data> => ({ status: "ready", data });
const UNAVAILABLE = { status: "unavailable" } as const;
const LOADING = { status: "loading" } as const;
const FAILED = { status: "error", message: "The controller did not answer" } as const;
const LIVE: Pick<CrewSources, "isFresh" | "waitingChatIds" | "chats"> = { isFresh: true, waitingChatIds: [], chats: [] };

const detail = (checks: Loadable<QuestChecks>, receipts: Loadable<readonly GateReceipt[]> = LOADING, quest = LOGIN, sources = LIVE) => questDetail(quest, checks, receipts, sources);
const ids = (rows: readonly (readonly QuestStageView[])[]) => rows.map((row) => row.map((stage) => stage.id));
const stageOf = (rows: readonly (readonly QuestStageView[])[], id: string) => rows.flat().find((stage) => stage.id === id);

test("stages that run together sit side by side in the order the quest runs them", () => {
  assert.deepEqual(ids(detail(ready(QUEST_CHECKS)).rows), [["plan"], ["build"], ["review", "test"]]);
});

test("each stage carries its goblin, its name and its state as the engine reports them", () => {
  const stages = detail(ready(QUEST_CHECKS)).rows.flat();
  assert.deepEqual(
    stages.map(({ name, persona, state, isReached }) => [name, persona, state, isReached]),
    [
      ["Plan", "planner", "done", true],
      ["Build", "builder", "done", true],
      ["Review", "reviewer", "working", true],
      ["Test", "tester", "working", true],
    ],
  );
});

test("stages the engine plans but has not started follow the started ones, waiting where the graph puts them", () => {
  const started = task("Login timeout fix", { steps: LOGIN_STEPS.slice(0, 3) });
  const rows = detail(ready(QUEST_CHECKS), LOADING, started).rows;
  assert.deepEqual(ids(rows), [["plan"], ["build"], ["review", "test"]]);
  const planned = stageOf(rows, "test");
  assert.deepEqual([planned?.name, planned?.persona, planned?.state, planned?.isReached], ["Test", "tester", "idle", false]);
  assert.deepEqual(stageOf(rows, "test")?.checks, stageOf(detail(ready(QUEST_CHECKS)).rows, "test")?.checks);
});

test("a failed check shows its result, who ran it, its commit and the evidence the engine holds", () => {
  assert.deepEqual(stageOf(detail(ready(QUEST_CHECKS)).rows, "test")?.checks, {
    status: "ready",
    data: [
      {
        id: "acceptance-tests",
        name: "Acceptance tests",
        result: "failed",
        resultText: "1 of 4 failed",
        byline: "Run by the engine on commit 4f2a91c",
        evidence: {
          command: "npm run test:browser",
          output: ["login keeps the session after 30 minutes", "expected the dashboard, found the sign-in page"],
          findings: ["The refresh timer starts after the token has expired"],
          facts: [{ label: "Receipt", value: "receipt-acceptance-tests" }],
        },
      },
      { id: "product-test", name: "Product test", result: "not_run", resultText: "not run", byline: "To be run by the tester", evidence: null },
    ],
  });
});

const shownChecks = (id: string) => {
  const checks = stageOf(detail(ready(QUEST_CHECKS)).rows, id)?.checks;
  return checks?.status === "ready" ? checks.data.map(({ name, byline, resultText, result }) => [name, byline, resultText, result]) : checks;
};

test("a check says in plain words who ran it and on which commit, and a check with no summary reads as its result", () => {
  assert.deepEqual(shownChecks("review"), [
    ["Review", "Run by the reviewer on commit 4f2a91c", "approved", "passed"],
    ["Security review", "To be run by the reviewer", "not run", "not_run"],
  ]);
  assert.deepEqual(shownChecks("build"), [
    ["Type check", "Run by the engine on commit 4f2a91c", "passed", "passed"],
    ["Unit tests", "Run by the engine on commit 4f2a91c", "212 passed", "passed"],
    ["Rules", "Run by the engine on commit 4f2a91c", "6 hold", "passed"],
  ]);
});

test("a stage's checks run in order: the ones that ran as the engine lists them, then the ones still to run", () => {
  const [plan] = QUEST_CHECKS.stages;
  const passed: QuestCheck = { id: "ran", name: "Ran", result: "passed", ran_by: { kind: "engine" }, commit: "4f2a91c", evidence: { receipt_id: "receipt-ran", findings: [] } };
  const reported: QuestCheck[] = [
    { id: "first-waiting", name: "First waiting", result: "not_run", ran_by: { kind: "engine" } },
    { ...passed, id: "ran-first" },
    { id: "second-waiting", name: "Second waiting", result: "not_run", ran_by: { kind: "goblin", step_id: "review" } },
    { ...passed, id: "ran-second", result: "failed" },
  ];
  const checks = stageOf(detail(ready({ ...QUEST_CHECKS, stages: [{ ...plan, checks: reported }] })).rows, "plan")?.checks;
  assert.deepEqual(checks?.status === "ready" ? checks.data.map((check) => check.id) : checks, ["ran-first", "ran-second", "first-waiting", "second-waiting"]);
});

test("a check a goblin of an unknown stage ran is named plainly", () => {
  const [plan] = QUEST_CHECKS.stages;
  const reported: QuestCheck[] = [{ ...plan.checks[0], ran_by: { kind: "goblin", step_id: "nowhere" } }];
  const checks = stageOf(detail(ready({ ...QUEST_CHECKS, stages: [{ ...plan, checks: reported }] })).rows, "plan")?.checks;
  assert.deepEqual(checks?.status === "ready" ? checks.data.map((check) => check.byline) : checks, ["Run by a goblin on commit 9b1d3e7"]);
});

test("a stage the report gives no checks, or leaves out, has no checks", () => {
  const [plan] = QUEST_CHECKS.stages;
  const rows = detail(ready({ ...QUEST_CHECKS, stages: [{ ...plan, checks: [] }] })).rows;
  assert.deepEqual(stageOf(rows, "plan")?.checks, { status: "ready", data: [] });
  assert.deepEqual(stageOf(rows, "build")?.checks, { status: "ready", data: [] });
  assert.deepEqual(ids(rows), [["plan"], ["build"], ["review"], ["test"]]);
});

test("a stage the engine skipped is named beside the tier with its reason", () => {
  const skipped = { ...QUEST_CHECKS, tier: "deep", skipped: [{ stage: "product_test", reason: "no built product to test" }] } satisfies QuestChecks;
  assert.equal(detail(ready(skipped)).tier, "Deep checking. Product test skipped: no built product to test");
  assert.equal(detail(ready({ ...skipped, skipped: [] })).tier, "Deep checking");
});

test("the tier names how the quest is checked, and is absent until the engine reports it", () => {
  assert.equal(detail(ready(QUEST_CHECKS)).tier, "Standard checking");
  assert.equal(detail(ready({ ...QUEST_CHECKS, tier: "critical" })).tier, "Critical checking");
  assert.equal(detail(UNAVAILABLE).tier, null);
  assert.equal(detail(ready({ ...QUEST_CHECKS, tier: null, tier_note: "No checking tier was recorded" })).tier, "No checking tier was recorded");
  assert.equal(detail(ready({ ...QUEST_CHECKS, tier: null })).tier, null);
});

test("while the engine does not report checks, a stage says so and a gate it ran is still its check", () => {
  const rows = detail(UNAVAILABLE, ready([GATE_PASSED])).rows;
  assert.deepEqual(ids(rows), [["plan"], ["build"], ["review"], ["test"]]);
  assert.deepEqual(stageOf(rows, "plan")?.checks, UNAVAILABLE);
  assert.deepEqual(stageOf(rows, "test")?.checks, {
    status: "ready",
    data: [
      {
        id: "verify-1",
        name: "Project checks",
        result: "passed",
        resultText: "passed",
        byline: "Run by the engine on commit 4f2a91c",
        evidence: {
          command: "cargo test",
          output: [],
          findings: [],
          facts: [
            { label: "Receipt", value: "verify-1" },
            { label: "Snapshot", value: "sha256:9c1e44b2d07a" },
            { label: "Environment", value: "local-default-v1" },
          ],
        },
      },
    ],
  });
});

test("a gate that failed keeps its error as evidence", () => {
  const quest = task("Checkout retry", { steps: [{ id: "test", kind: "verify", state: "failed", gate_id: "verify-2" }] });
  assert.deepEqual(stageOf(detail(UNAVAILABLE, ready([GATE_FAILED]), quest).rows, "test")?.checks, {
    status: "ready",
    data: [
      {
        id: "verify-2",
        name: "Project checks",
        result: "failed",
        resultText: "failed",
        byline: "Run by the engine on commit 9b1d3e7",
        evidence: {
          command: "cargo test checkout",
          output: ["test checkout::retry_twice failed"],
          findings: [],
          facts: [
            { label: "Receipt", value: "verify-2" },
            { label: "Environment", value: "local-default-v1" },
          ],
        },
      },
    ],
  });
});

test("a gate still running has not run its check", () => {
  const quest = task("Export speed", { steps: [{ id: "test", kind: "verify", state: "running", gate_id: "verify-3" }] });
  assert.deepEqual(stageOf(detail(UNAVAILABLE, ready([GATE_RUNNING]), quest).rows, "test")?.checks, {
    status: "ready",
    data: [{ id: "verify-3", name: "Project checks", result: "not_run", resultText: "not run", byline: "To be run by the engine", evidence: null }],
  });
});

const PENDING_CASES: readonly { name: string; checks: Loadable<QuestChecks>; receipts: Loadable<readonly GateReceipt[]>; plan: unknown; test: unknown }[] = [
  { name: "checks on their way", checks: LOADING, receipts: LOADING, plan: LOADING, test: LOADING },
  { name: "checks that could not be read", checks: FAILED, receipts: LOADING, plan: FAILED, test: FAILED },
  { name: "receipts on their way", checks: UNAVAILABLE, receipts: LOADING, plan: UNAVAILABLE, test: LOADING },
  { name: "receipts that could not be read", checks: UNAVAILABLE, receipts: FAILED, plan: UNAVAILABLE, test: FAILED },
  { name: "a receipt the last read did not include", checks: UNAVAILABLE, receipts: ready([]), plan: UNAVAILABLE, test: LOADING },
];

for (const { name, checks, receipts, plan, test: verify } of PENDING_CASES) {
  test(`with ${name}, a stage shows that and no invented check`, () => {
    const rows = detail(checks, receipts).rows;
    assert.deepEqual(stageOf(rows, "plan")?.checks, plan);
    assert.deepEqual(stageOf(rows, "test")?.checks, verify);
  });
}

test("stale data never looks busy, and a goblin waiting on a card waits", () => {
  assert.deepEqual(
    detail(UNAVAILABLE, LOADING, LOGIN, { ...LIVE, isFresh: false }).rows.flat().map((stage) => stage.state),
    ["idle", "idle", "idle", "idle"],
  );
  assert.equal(stageOf(detail(UNAVAILABLE, LOADING, LOGIN, { ...LIVE, waitingChatIds: ["moss-chat"] }).rows, "review")?.state, "waiting");
});

const STEP_STATE_CASES: readonly (readonly [string, string])[] = [
  ["pending", "idle"],
  ["queued", "idle"],
  ["running", "working"],
  ["completed", "done"],
  ["failed", "failed"],
  ["uncertain", "waiting"],
  ["cancelled", "idle"],
  ["paused", "idle"],
];

for (const [state, expected] of STEP_STATE_CASES) {
  test(`a ${state} stage shows as ${expected}`, () => {
    const quest = task("one stage", { steps: [{ id: "build", kind: "implement", state }] });
    assert.equal(detail(UNAVAILABLE, LOADING, quest).rows[0][0].state, expected);
  });
}

test("the line reaches a stage once the engine reports work there, and not before", () => {
  const states = ["pending", "queued", "running", "completed", "failed", "uncertain", "cancelled"];
  const quest = task("every state", { steps: states.map((state) => ({ id: state, kind: "implement", state })) });
  assert.deepEqual(
    detail(UNAVAILABLE, LOADING, quest).rows.flat().map((stage) => [stage.id, stage.isReached]),
    [
      ["pending", false],
      ["queued", false],
      ["running", true],
      ["completed", true],
      ["failed", true],
      ["uncertain", true],
      ["cancelled", false],
    ],
  );
});

test("a stage of a kind this build does not know keeps the engine's word and the neutral goblin", () => {
  const quest = task("Ship it", { steps: [{ id: "deploy", kind: "deploy", state: "pending" }] });
  const [[stage]] = detail(UNAVAILABLE, LOADING, quest).rows;
  assert.deepEqual([stage.name, stage.persona], ["deploy", "general"]);
});

test("a quest with no stages yet has an empty map", () => {
  assert.deepEqual(detail(UNAVAILABLE, LOADING, task("Queued", { steps: [] })).rows, []);
});

const ATLAS: Project = { id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 };
const sources = (tasks: readonly TaskRecord[]): CrewSources => ({ chats: [], tasks, projects: [ATLAS], ceo: null, waitingChatIds: [], isFresh: true, nowMs: 0 });

test("the quest list has one row per quest in play, newest first, then each planned quest still waiting to start", () => {
  const earlierRun: QuestPlan["runs"][number] = { nodes: [{ id: "banner", task_id: "earlier-banner", project_id: "atlas", title: "Earlier banner", phase: "pending", reason: "scheduled for later" }] };
  const quests = questList(
    sources([
      task("old", { created_at_ms: 1 }),
      task("new", { created_at_ms: 9, state: "implementing" }),
      task("gone", { created_at_ms: 5, state: "cancelled" }),
      task("cleaned", { created_at_ms: 6, cleanup: "removed" }),
      task("checkout-charge", { title: "Retry failed charges", created_at_ms: 4 }),
    ]),
    [{ ...QUEST_PLAN, runs: [earlierRun, ...QUEST_PLAN.runs] }],
  );
  assert.deepEqual(
    quests.map(({ id, member, waitingReason }) => [id, member.title, member.repository, member.questId, waitingReason]),
    [
      ["new", "new", "Atlas", "new", null],
      ["checkout-charge", "Retry failed charges", "Atlas", "checkout-charge", null],
      ["old", "old", "Atlas", "old", null],
      ["checkout-banner", "Show the retry banner", "Atlas", "checkout-banner", "waiting for recorded Ready dependencies"],
      ["checkout-receipt", "Email the receipt", "Atlas", "checkout-receipt", null],
    ],
  );
});

test("a planned quest has no goblin yet, so it shows the neutral goblin at rest", () => {
  const planned = questList(sources([]), [QUEST_PLAN]).find((quest) => quest.id === "checkout-banner");
  assert.deepEqual(planned?.member, {
    id: "quest:checkout-banner",
    chatId: null,
    questId: "checkout-banner",
    persona: "general",
    state: "idle",
    title: "Show the retry banner",
    goblinName: null,
    roleName: "Goblin",
    repository: "Atlas",
    harness: null,
  });
  assert.equal(planned?.task, null);
  assert.equal(planned?.projectId, "atlas");
});

const conversation = (id: string, name: string | null): Chat => ({ id, name, title: id, kind: "codex", cwd: ATLAS.cwd, created_at_ms: 0, updated_at_ms: 0, turns: [] });

const NAMED_STAGE_CASES: readonly { case: string; names: Readonly<Record<string, string | null>>; review: string | undefined; test: string | undefined; bylines: readonly string[] }[] = [
  {
    case: "a stage whose session has a name carries it with its role, and its goblin's checks name it",
    names: { "moss-chat": "Moss" },
    review: "Moss the reviewer",
    test: undefined,
    bylines: ["Run by Moss on commit 4f2a91c", "To be run by Moss", "Run by the engine on commit 4f2a91c", "To be run by the tester"],
  },
  {
    case: "a stage whose session carries no name keeps the role words",
    names: { "moss-chat": null },
    review: undefined,
    test: undefined,
    bylines: ["Run by the reviewer on commit 4f2a91c", "To be run by the reviewer", "Run by the engine on commit 4f2a91c", "To be run by the tester"],
  },
];

for (const { case: description, names, review, test: testGoblin, bylines } of NAMED_STAGE_CASES) {
  test(description, () => {
    const chats = Object.entries(names).map(([id, name]) => conversation(id, name));
    const rows = detail(ready(QUEST_CHECKS), LOADING, LOGIN, { ...LIVE, chats }).rows;
    const shown = ["review", "test"].flatMap((id) => {
      const checks = stageOf(rows, id)?.checks;
      return checks?.status === "ready" ? checks.data.map((check) => check.byline) : [];
    });
    assert.deepEqual([stageOf(rows, "review")?.goblin, stageOf(rows, "test")?.goblin, shown], [review, testGoblin, bylines]);
  });
}

const QUEST_ROW_NAMES: readonly { case: string; name: string | null; expected: readonly [string | null, string] }[] = [
  { case: "names its current goblin", name: "Moss", expected: ["Moss", "Moss"] },
  { case: "shows the role of the stage it runs next when the session carries no name", name: null, expected: [null, "Tester"] },
];

for (const { case: description, name, expected } of QUEST_ROW_NAMES) {
  test(`a quest row ${description}`, () => {
    const chats = [conversation("planner-chat", "Iris"), conversation("pip-chat", "Pip"), conversation("moss-chat", name)];
    const [row] = questList({ ...sources([LOGIN]), chats }, []);
    assert.deepEqual([row.member.goblinName, nameOrRole(row.member)], expected);
  });
}

test("a quest that waits says what the engine reports it waits for, and a quest the engine gives no reason says none", () => {
  const quests = questList(
    sources([
      task("queued", { created_at_ms: 2, waiting_reason: "waiting for a running task to finish: this machine runs 1 session at once" }),
      task("uncertain", { created_at_ms: 1, state: "uncertain", waiting_reason: null }),
    ]),
    [],
  );
  assert.deepEqual(
    quests.map(({ id, member, waitingReason }) => [id, member.state, waitingReason]),
    [
      ["queued", "working", "waiting for a running task to finish: this machine runs 1 session at once"],
      ["uncertain", "waiting", null],
    ],
  );
});

const STUDIO: Project = { id: "studio", name: "Studio", cwd: "/projects/studio", created_at_ms: 0 };

test("quests are grouped under their project's name, each project where its newest quest falls, and a project the engine does not report goes last with no name", () => {
  const quests = questList(
    sources([
      task("atlas-old", { created_at_ms: 1 }),
      task("studio-new", { created_at_ms: 9, project_id: "studio" }),
      task("ghost", { created_at_ms: 8, project_id: "unregistered" }),
      task("atlas-new", { created_at_ms: 7 }),
      task("studio-old", { created_at_ms: 2, project_id: "studio" }),
    ]),
    [{ ...QUEST_PLAN, runs: [{ nodes: [{ ...QUEST_PLAN.runs[0].nodes[1], project_id: "studio" }] }] }],
  );
  assert.deepEqual(
    questGroups(quests, [ATLAS, STUDIO]).map((group) => [group.projectId, group.projectName, group.quests.map((quest) => quest.id)]),
    [
      ["studio", "Studio", ["studio-new", "studio-old", "checkout-banner"]],
      ["atlas", "Atlas", ["atlas-new", "atlas-old"]],
      [null, null, ["ghost"]],
    ],
  );
});

test("no quests make no groups", () => {
  assert.deepEqual(questGroups([], [ATLAS]), []);
});
