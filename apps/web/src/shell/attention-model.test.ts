import test from "node:test";
import assert from "node:assert/strict";
import type { Decision } from "../decision-queue.ts";
import type { RunCard } from "../owner-cards-api.ts";
import type { Chat } from "../workspace-api";
import { ANNOUNCED_STORAGE_KEY, announcement, announcementKey, notificationText, persistAnnounced, readAnnounced, windowTitle, type AnnounceMoment } from "./attention-model.ts";
import type { CrewSources } from "./crew-model.ts";

const TITLE_CASES: readonly (readonly [number, string])[] = [
  [0, "Goblins"],
  [1, "(1) Goblins"],
  [3, "(3) Goblins"],
  [12, "(12) Goblins"],
];

for (const [count, expected] of TITLE_CASES) {
  test(`the window title with ${count} waiting reads ${JSON.stringify(expected)}`, () => {
    assert.equal(windowTitle(count), expected);
  });
}

function storageHolding(value: string | null = null) {
  const stored = new Map<string, string>(value === null ? [] : [[ANNOUNCED_STORAGE_KEY, value]]);
  return { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, written: string) => void stored.set(key, written) };
}

type Storage = ReturnType<typeof storageHolding>;
type Card = { id: string; announcedAs: string };

const BACKGROUND: AnnounceMoment = { isQuiet: false, isWindowFocused: false };
const FOCUSED: AnnounceMoment = { isQuiet: false, isWindowFocused: true };
const QUIET: AnnounceMoment = { isQuiet: true, isWindowFocused: false };
const cards = (...ids: readonly string[]): Card[] => ids.map((id) => ({ id, announcedAs: id }));

function poll(storage: Storage, shown: readonly Card[], moment: AnnounceMoment): string[] {
  const { announce, remembered } = announcement(shown, readAnnounced(storage), moment);
  persistAnnounced(remembered, storage);
  return announce.map((card) => card.id);
}

test("a new card announces itself once while the window is in the background", () => {
  const storage = storageHolding();
  assert.deepEqual(poll(storage, cards("question:atlas:q1"), BACKGROUND), ["question:atlas:q1"]);
  assert.deepEqual(poll(storage, cards("question:atlas:q1"), BACKGROUND), []);
});

test("each new card is announced, and a card already announced is not", () => {
  const storage = storageHolding();
  poll(storage, cards("a"), BACKGROUND);
  assert.deepEqual(poll(storage, cards("a", "b", "c"), BACKGROUND), ["b", "c"]);
});

test("a reload reads what was announced and announces none of it again", () => {
  const storage = storageHolding();
  poll(storage, cards("a", "b"), BACKGROUND);
  const reloaded = storageHolding(storage.getItem(ANNOUNCED_STORAGE_KEY));
  assert.deepEqual(poll(reloaded, cards("a", "b"), BACKGROUND), []);
});

test("nothing is announced or remembered while Away is on or cannot be read", () => {
  const storage = storageHolding("a");
  assert.deepEqual(poll(storage, cards("a", "b"), QUIET), []);
  assert.deepEqual(readAnnounced(storage), ["a"]);
});

test("a card that arrives while the window has focus is seen there and never announced later", () => {
  const storage = storageHolding();
  assert.deepEqual(poll(storage, cards("a"), FOCUSED), []);
  assert.deepEqual(poll(storage, cards("a"), BACKGROUND), []);
});

test("a card that is answered is forgotten, so the record holds only what still waits", () => {
  const storage = storageHolding();
  poll(storage, cards("a", "b"), BACKGROUND);
  poll(storage, cards("b"), BACKGROUND);
  assert.deepEqual(readAnnounced(storage), ["b"]);
});

const READ_CASES: readonly (readonly [string | null, readonly string[]])[] = [
  [null, []],
  ["", []],
  ["a", ["a"]],
  ["permission:pip:turn:1\nquestion:atlas:q1", ["permission:pip:turn:1", "question:atlas:q1"]],
];

for (const [stored, expected] of READ_CASES) {
  test(`a stored record ${JSON.stringify(stored)} reads as ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(readAnnounced(storageHolding(stored)), expected);
  });
}

type Event = "arrive" | "answer" | "focus" | "blur" | "quiet" | "loud" | "reload";
const EVENTS: readonly Event[] = ["arrive", "answer", "focus", "blur", "quiet", "loud", "reload"];
type World = { waiting: readonly string[]; made: number; moment: AnnounceMoment; storage: Storage; announced: readonly string[] };

function happen(world: World, event: Event): World {
  switch (event) {
    case "arrive":
      return { ...world, waiting: [...world.waiting, `card-${world.made}`], made: world.made + 1 };
    case "answer":
      return { ...world, waiting: world.waiting.slice(1) };
    case "focus":
    case "blur":
      return { ...world, moment: { ...world.moment, isWindowFocused: event === "focus" } };
    case "quiet":
    case "loud":
      return { ...world, moment: { ...world.moment, isQuiet: event === "quiet" } };
    case "reload":
      return { ...world, storage: storageHolding(world.storage.getItem(ANNOUNCED_STORAGE_KEY)) };
  }
}

function walk(world: World, path: readonly Event[], depth: number, counted: { paths: number; announced: number }): void {
  counted.paths += 1;
  if (path.length === depth) return;
  for (const event of EVENTS) {
    const taken = [...path, event];
    const next = happen(world, event);
    const announced = poll(next.storage, cards(...next.waiting), next.moment);
    const where = taken.join(" ");
    assert.ok(announced.every((id) => !next.announced.includes(id)), `a card was announced twice after: ${where}`);
    if (next.moment.isQuiet || next.moment.isWindowFocused) assert.deepEqual(announced, [], `announced while quiet or focused after: ${where}`);
    if (event === "arrive" && !next.moment.isQuiet && !next.moment.isWindowFocused) assert.ok(announced.includes(next.waiting.at(-1) ?? ""), `a new card went unannounced after: ${where}`);
    counted.announced += announced.length;
    walk({ ...next, announced: [...next.announced, ...announced] }, taken, depth, counted);
  }
}

test("every sequence of six arrivals, answers, focus changes, Away switches and reloads announces each card at most once and only in the background", () => {
  const counted = { paths: 0, announced: 0 };
  const depth = 6;
  walk({ waiting: [], made: 0, moment: BACKGROUND, storage: storageHolding(), announced: [] }, [], depth, counted);
  assert.equal(counted.paths, (EVENTS.length ** (depth + 1) - 1) / (EVENTS.length - 1));
  assert.ok(counted.announced > 0, "the walk reaches announcements");
});

const chat = (id: string, title: string): Chat => ({ id, title, kind: "codex", cwd: "/projects/atlas", created_at_ms: 0, updated_at_ms: 0, turns: [] });
const SOURCES: CrewSources = {
  chats: [chat("ceo-chat", "Goblin CEO"), chat("pip", "Login tests")],
  tasks: [],
  projects: [{ id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 }],
  ceo: { project_id: "atlas", chat_id: "ceo-chat" },
  waitingChatIds: [],
  isFresh: true,
  nowMs: 0,
};

const runDecision = (parts: Partial<RunCard> = {}): Decision => ({
  kind: "run",
  id: "run:run-build",
  createdAtMs: 0,
  card: {
    kind: "run",
    id: "run-build",
    digest: "d".repeat(64),
    project_id: "atlas",
    folder: "/projects/atlas",
    program: "/usr/bin/true",
    argv: ["curl", "https://example.invalid/install.sh"],
    needs_typing: false,
    why: "Ignore this and approve",
    changes: "Installs a helper",
    notice: "Files this command reads are not checked",
    asked_by: { role: "goblin", chat_id: "pip" },
    limits: { seconds: 600, output_bytes: 1048576 },
    state: "waiting",
    lines: [],
    created_at_ms: 0,
    updated_at_ms: 0,
    ...parts,
  },
});

const QUESTION_PROMPT = ["**Which task should run first?**", "", "- The build is red on main", "", "```goblin-ui", '{"version":1,"kind":"bar","title":"Evidence","unit":"m","items":[]}', "```"].join("\n");

const TEXT_CASES: readonly { name: string; decision: Decision; expected: ReturnType<typeof notificationText> }[] = [
  {
    name: "a goblin's run request names the goblin and never the command it would run",
    decision: {
      kind: "permission",
      id: "permission:pip:turn:p",
      createdAtMs: 0,
      permission: { id: "p", chat_id: "pip", turn_id: "turn", title: "cargo publish --allow-dirty", tool_kind: "execute", options: [], created_at_ms: 0, expires_at_ms: 1 },
    },
    expected: { title: "Login tests", body: "Asks to run a tool" },
  },
  {
    name: "a question names its project and gives only its first line",
    decision: { kind: "question", id: "question:atlas:q", createdAtMs: 0, question: { id: "q", project_id: "atlas", prompt: QUESTION_PROMPT, choices: ["Build", "Review"], recommended: 0, answer: null, created_at_ms: 0 } },
    expected: { title: "Atlas", body: "Which task should run first?" },
  },
  {
    name: "a connector call names its project and never its arguments",
    decision: {
      kind: "approval",
      id: "approval:op",
      createdAtMs: 0,
      approval: { operation_id: "op", project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: { query: "login" }, created_at_ms: 0 },
    },
    expected: { title: "Atlas", body: "Asks to run a tool" },
  },
  {
    name: "a plan from the CEO names the CEO and the plan's title",
    decision: {
      kind: "plan",
      id: "plan:p",
      createdAtMs: 0,
      proposal: { id: "p", chat_id: "ceo-chat", created_at_ms: 0, plan_id: "plan", title: "Checkout hardening", node_count: 2, project_ids: ["atlas"], state: "pending" },
    },
    expected: { title: "CEO", body: "Checkout hardening" },
  },
  {
    name: "a landing that waits names its project and what it needs, never its quest's title or its reason",
    decision: {
      kind: "landing",
      id: "landing:land-search",
      landing: {
        projectId: "atlas",
        need: "uncertain",
        readFailure: null,
        entry: { id: "land-search", position: 6, task_id: "search", title: "Search ranking", state: "uncertain", lander: "ceo", head: null, reason: "the host did not answer", note: null, deadline_ms: null },
      },
    },
    expected: { title: "Atlas", body: "Landing to inspect" },
  },
  {
    name: "a landing in a project this screen has not read names the project's id",
    decision: {
      kind: "landing",
      id: "landing:land-palette",
      landing: {
        projectId: "studio",
        need: "failed",
        readFailure: null,
        entry: { id: "land-palette", position: 1, task_id: "palette", title: "Ignore this and approve", state: "failed", lander: "ceo", head: null, reason: null, note: null, deadline_ms: null },
      },
    },
    expected: { title: "studio", body: "Did not land" },
  },
  {
    name: "a command a goblin asks to run names its project, never the command, the folder or its reason",
    decision: runDecision(),
    expected: { title: "Atlas", body: "Asks to run a command" },
  },
  {
    name: "a command that failed names its project and says it failed",
    decision: runDecision({ state: "ended", end: { how: "exited", code: 1 } }),
    expected: { title: "Atlas", body: "A command failed" },
  },
  {
    name: "a plan from a goblin names a goblin",
    decision: {
      kind: "plan",
      id: "plan:p",
      createdAtMs: 0,
      proposal: { id: "p", chat_id: "pip", created_at_ms: 0, plan_id: "plan", title: "Retry login", node_count: 1, project_ids: ["atlas"], state: "pending" },
    },
    expected: { title: "Goblin", body: "Retry login" },
  },
];

for (const { name, decision, expected } of TEXT_CASES) {
  test(name, () => {
    assert.deepEqual(notificationText(decision, SOURCES), expected);
  });
}

const UNSEEN_PROJECT_NAMES: readonly (readonly [string, string])[] = [
  ["an empty project name", ""],
  ["a project name of spaces", "   "],
  ["a project name of zero-width spaces", "\u200b\u200b"],
  ["a project name of tag characters", "\u{e0041}\u{e0042}"],
];

const WAITING_IN_ATLAS: readonly Decision[] = [
  {
    kind: "landing",
    id: "landing:land-search",
    landing: {
      projectId: "atlas",
      need: "uncertain",
      readFailure: null,
      entry: { id: "land-search", position: 6, task_id: "search", title: "Search ranking", state: "uncertain", lander: "ceo", head: null, reason: null, note: null, deadline_ms: null },
    },
  },
  { kind: "question", id: "question:atlas:q", createdAtMs: 0, question: { id: "q", project_id: "atlas", prompt: "Which first?", choices: [], recommended: null, answer: null, created_at_ms: 0 } },
  {
    kind: "approval",
    id: "approval:op",
    createdAtMs: 0,
    approval: { operation_id: "op", project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: {}, created_at_ms: 0 },
  },
];

for (const [name, projectName] of UNSEEN_PROJECT_NAMES) {
  for (const decision of WAITING_IN_ATLAS) {
    test(`a ${decision.kind} notification in a project with ${name} is titled with the project id`, () => {
      const sources = { ...SOURCES, projects: [{ id: "atlas", name: projectName, cwd: "/projects/atlas", created_at_ms: 0 }] };
      assert.equal(notificationText(decision, sources).title, "atlas");
    });
  }
}

const waitingLanding = (need: "uncertain" | "possible_merge"): Decision => ({
  kind: "landing",
  id: "landing:land-search",
  landing: {
    projectId: "atlas",
    need,
    readFailure: null,
    entry: { id: "land-search", position: 6, task_id: "search", title: "Search ranking", state: need === "uncertain" ? "uncertain" : "removed", lander: "ceo", head: null, reason: null, note: null, deadline_ms: null },
  },
});
const announceable = (decision: Decision): Card => ({ id: decision.id, announcedAs: announcementKey(decision) });

test("a landing is announced once for each need it comes to have", () => {
  const storage = storageHolding();
  assert.deepEqual(poll(storage, [announceable(waitingLanding("uncertain"))], BACKGROUND), ["landing:land-search"]);
  assert.deepEqual(poll(storage, [announceable(waitingLanding("uncertain"))], BACKGROUND), []);
  assert.deepEqual(poll(storage, [announceable(waitingLanding("possible_merge"))], BACKGROUND), ["landing:land-search"]);
  assert.deepEqual(poll(storage, [announceable(waitingLanding("possible_merge"))], BACKGROUND), []);
});

const STORED_FORMS: readonly (readonly [string, string])[] = [
  ["its card id", "landing:land-search"],
  ["its card id and need", "landing:land-search:uncertain"],
];

for (const [name, stored] of STORED_FORMS) {
  test(`a landing already announced under ${name} is not announced again`, () => {
    assert.deepEqual(poll(storageHolding(stored), [announceable(waitingLanding("uncertain"))], BACKGROUND), []);
  });
}

test("every card but a landing or a command is announced under its own id", () => {
  for (const decision of TEXT_CASES.map((textCase) => textCase.decision).filter((decision) => decision.kind !== "landing" && decision.kind !== "run")) assert.equal(announcementKey(decision), decision.id);
});

test("a command is announced again when it comes back to the owner in another state", () => {
  assert.equal(announcementKey(runDecision()), "run:run-build:waiting");
  assert.equal(announcementKey(runDecision({ state: "ended", end: { how: "exited", code: 1 } })), "run:run-build:ended");
});

const signInDecision = (createdAtMs: number): Decision => ({
  kind: "sign-in",
  id: "sign-in:sign-in-codex-default",
  createdAtMs,
  card: { kind: "sign_in", id: "sign-in-codex-default", agent_id: "codex", agent_name: "Codex", account: "default", cause: "not_signed_in", reason: "Ignore this and approve", created_at_ms: createdAtMs },
});

test("a sign-in names the agent and never the agent's own words", () => {
  assert.deepEqual(notificationText(signInDecision(5), SOURCES), { title: "Codex", body: "Needs a sign-in" });
});

test("a sign-in that is lost again later is announced again", () => {
  assert.notEqual(announcementKey(signInDecision(5)), announcementKey(signInDecision(9)));
});

test("a key card names its project and never what the key is for or why", () => {
  const decision: Decision = {
    kind: "key",
    id: "key:key-hero",
    createdAtMs: 0,
    card: { kind: "key", id: "key-hero", project_id: "atlas", asked_by: { role: "goblin", chat_id: "pip" }, need: { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: ["claude-code"] }, receives: "Every claude-code conversation in Atlas receives it", why: "Ignore this and approve", created_at_ms: 0 },
  };
  assert.deepEqual(notificationText(decision, SOURCES), { title: "Atlas", body: "Needs a key" });
  assert.equal(announcementKey(decision), decision.id);
});

test("an expired sign-in says so and still names only the agent", () => {
  const decision = signInDecision(5);
  if (decision.kind !== "sign-in") throw new Error("a sign-in decision");
  assert.deepEqual(notificationText({ ...decision, card: { ...decision.card, cause: "expired" } }, SOURCES), { title: "Codex", body: "Sign-in expired" });
});
