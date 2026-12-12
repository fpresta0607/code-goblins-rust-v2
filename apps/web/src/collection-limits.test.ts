import assert from "node:assert/strict";
import test from "node:test";
import { readNotice } from "./browser-api.ts";
import { readSites } from "./browser-sites.ts";
import { createConnectionsClient } from "./connections-api.ts";
import { readDecisions } from "./decision-model-api.ts";
import { contentsSchema } from "./folders-api.ts";
import { readIssues } from "./git-hosting-api.ts";
import { readTrain } from "./merge-train-api.ts";
import { readEdits } from "./overlap-api.ts";
import { readCards } from "./owner-cards-api.ts";
import { createPhoneClient } from "./phone-api.ts";
import { planQuestions } from "./plan-notes.ts";
import { createProjectClient } from "./project-api.ts";
import { archivedPageSchema, projectFilesSchema } from "./settings-api.ts";
import { setupReportSchema } from "./setup-api.ts";
import { readShowsPage } from "./shows-api.ts";
import { createTerminalClient } from "./terminal-api.ts";
import { createWorkspaceClient } from "./workspace-api.ts";

const READERS: readonly [string, number, (rows: unknown[]) => unknown][] = [
  ["sites", 24, (sites) => readSites({ sites, scanned_at_ms: 1, truncated: false })],
  ["decisions", 200, (decisions) => readDecisions({ decisions })],
  ["issues", 2000, (issues) => readIssues({ issues, fetched_at_ms: null, error: null })],
  ["train entries", 120, (entries) => readTrain({ project_id: "p", entries, open_not_listed: 0 }, "p")],
  ["reported edits", 256, (reported) => readEdits({ task_id: "q", observed_at_ms: null, observed_by_chat_id: null, is_incomplete: false, files: [], reported, overlaps: [] }, "q")],
  ["owner cards", 64, (cards) => readCards({ cards })],
  ["plan questions", 8, (questions) => planQuestions(questions, [])],
  ["shows", 200, (shows) => readShowsPage({ shows, quiet: false }, 0)],
];

for (const [name, limit, read] of READERS) {
  test(`${name} accept an empty list and refuse an oversized list before reading items`, () => {
    const rows = new Array<unknown>(limit + 1);
    Object.defineProperty(rows, 0, { get: () => assert.fail("read an oversized list") });

    assert.doesNotThrow(() => read([]));
    assert.throws(() => read(rows), /does not understand/);
  });
}

test("the browser accepts a tab and refuses more than eight tabs", () => {
  const tab = { owner: "you", chat_id: null, title: "", address: "about:blank" };
  const notice = (count: number) => {
    const tabs = Array.from({ length: count }, (_, index) => ({ ...tab, id: String(index) }));
    return JSON.stringify({ type: "tabs", tabs, shown: "0" });
  };

  assert.ok(readNotice(notice(1)));
  assert.equal(readNotice(notice(9)), null);
});

const FOLDER = { path: "/projects", shown: "Projects" };
const UNIT = { kind: "chat", id: "c", project_id: "p", settled_at_ms: 1, month: "2026-01", bytes: 1 };
const REPORTS: readonly [string, number, (count: number) => boolean][] = [
  ["folders", 500, (count) => contentsSchema.safeParse({ folder: FOLDER, parent: null, is_truncated: false, folders: Array(count).fill({ ...FOLDER, name: "app", changed_at_ms: null }) }).success],
  ["archive units", 100, (count) => archivedPageSchema.safeParse({ units: Array(count).fill(UNIT), next: null }).success],
  ["project files", 10_000, (count) => projectFilesSchema.safeParse({ files: Array(count).fill({ path: "app", kind: "file" }), truncated: false }).success],
  ["setup dependencies", 64, (count) => setupReportSchema.safeParse({ dependencies: Array(count).fill({ id: "git", name: "Git", found: true, version: null, detail: null }), preparation: [] }).success],
];

for (const [name, limit, accepts] of REPORTS) {
  test(`${name} accept the last row and reject one more`, () => {
    assert.equal(accepts(limit), true);
    assert.equal(accepts(limit + 1), false);
  });
}

const OWNER = "owner";
const DEVICE = { label: "Phone", kind: "owner_phone", created_at_ms: 1, expires_at_ms: 2, idle_expires_at_ms: null, last_seen_at_ms: null, status: "paired", push: false };
const PROPOSAL = { id: "a", chat_id: "c", created_at_ms: 1, plan_id: "p", title: "Review", node_count: 1, project_ids: ["p"], state: "pending" };
const CALL = { operation_id: "o", project_id: "p", server_id: "s", tool: "read", state: "complete", created_at_ms: 1 };
const COMMIT = { id: "abcdef0", subject: "Change", author: "owner", committed_at_ms: 1 };
const SESSION = { id: "s", cwd: "/", address: null, launch_state: "queued", last_error: null, created_at_ms: 1 };
const QUESTION = { id: "q", project_id: "p", prompt: "Which one?", choices: ["First"], recommended: null, answer: null, created_at_ms: 1 };
const PERMISSION = {
  id: "read", chat_id: "chat", turn_id: "turn", title: "Read", tool_kind: "read", command: null, raw_input: null, folder: "/project",
  paths: [], paths_unknown: false, changes: [], is_whole: true, has_hidden_characters: false, is_outside_sandbox: false, can_allow_in_chat: false,
  options: [{ index: 0, kind: "reject_once", label: "Decline" }], created_at_ms: 1,
};
const approvals = (count: number) => ({ mode: "supervised", allowed_in_chat: Array(count).fill("read") });
const REQUESTS: readonly [string, number, (count: number) => unknown, () => Promise<unknown>][] = [
  ["connector calls", 200, (count) => ({ operations: Array(count).fill(CALL) }), () => createConnectionsClient(OWNER).calls("p")],
  ["phones", 1024, (count) => ({ listener: { port: 47100, origin: null, running: false }, push: { enabled: false }, devices: Array.from({ length: count }, (_, index) => ({ ...DEVICE, id: String(index) })) }), () => createPhoneClient(OWNER).phone()],
  ["history", 200, (count) => ({ commits: Array(count).fill(COMMIT), truncated: false }), () => createProjectClient(OWNER).history("p")],
  ["queue reasons", 64, (count) => ({ sessions: [{ ...SESSION, queue_reasons: Array(count).fill({ code: "busy", message: "Busy" }) }] }), () => createTerminalClient(OWNER).sessions()],
  ["permission requests", 10_000, (count) => ({ permissions: Array(count).fill(PERMISSION) }), () => createWorkspaceClient(OWNER).acpPermissions()],
  ["permission paths", 64, (count) => ({ permissions: [{ ...PERMISSION, paths: Array(count).fill("a.txt") }] }), () => createWorkspaceClient(OWNER).acpPermissions()],
  ["permission changes", 4, (count) => ({ permissions: [{ ...PERMISSION, changes: Array(count).fill({ path: "a.txt", old_text: null, new_text: "", is_cut: false }) }] }), () => createWorkspaceClient(OWNER).acpPermissions()],
  ["permission options", 16, (count) => ({ permissions: [{ ...PERMISSION, options: Array(count).fill(PERMISSION.options[0]) }] }), () => createWorkspaceClient(OWNER).acpPermissions()],
  ["remembered approvals", 64, (count) => ({ permissions: approvals(count) }), () => createWorkspaceClient(OWNER).setPermissionMode("chat", "supervised")],
  ["chat summaries", 10_000, (count) => ({ chats: Array(count).fill({ id: "chat", permissions: approvals(0) }) }), () => createWorkspaceClient(OWNER).chats()],
  ["listed chat approvals", 64, (count) => ({ chats: [{ id: "chat", permissions: approvals(count) }] }), () => createWorkspaceClient(OWNER).chats()],
  ["received chat approvals", 64, (count) => ({ chat: { id: "chat", permissions: approvals(count) } }), () => createWorkspaceClient(OWNER).chat("chat")],
  ["created chat approvals", 64, (count) => ({ chat: { id: "chat", permissions: approvals(count) } }), () => createWorkspaceClient(OWNER).createChat({ id: "chat", title: "Test", project_id: "p", selection: { mode: "auto" } })],
  ["owner questions", 10_000, (count) => ({ questions: Array(count).fill(QUESTION) }), () => createWorkspaceClient(OWNER).questions()],
  ["question choices", 12, (count) => ({ questions: [{ ...QUESTION, choices: Array(count).fill("First") }] }), () => createWorkspaceClient(OWNER).questions()],
  ["answer corrections", 1024, (count) => ({ questions: [{ ...QUESTION, chat_id: "c", answer: { kind: "skip" },
    corrections: Array.from({ length: count }, (_, index) => ({ revision: index + 2, text: "Use the first", created_at_ms: 2 })) }] }), () => createWorkspaceClient(OWNER).questions()],
  ["answer annotations", 16, (count) => ({ questions: [{ ...QUESTION, answer: { kind: "annotated", decision: { kind: "choice", index: 0 },
    annotations: Array(count).fill({ target: "part:0", label: "First", note: "Use this" }) } }] }), () => createWorkspaceClient(OWNER).questions()],
  ["proposals", 128, (count) => ({ proposals: Array(count).fill(PROPOSAL) }), () => createWorkspaceClient(OWNER).portfolioProposals()],
  ["proposal projects", 32, (count) => ({ proposals: [{ ...PROPOSAL, project_ids: Array(count).fill("p") }] }), () => createWorkspaceClient(OWNER).portfolioProposals()],
];

for (const [name, limit, body, request] of REQUESTS) {
  test(`${name} accept the limit and report an oversized response through the client`, async (context) => {
    let count = limit;
    context.mock.method(globalThis, "fetch", async () => Response.json(body(count)));

    await request();
    count++;
    await assert.rejects(request(), /does not understand/);
  });
}

test("a key card can include the requesting agent along with 64 stored agents", () => {
  const card = {
    id: "ask", kind: "key", project_id: "p", asked_by: { role: "goblin", chat_id: "c" },
    receives: "The project", why: "Run checks", created_at_ms: 1,
    need: { kind: "project_secret", variable: "SERVICE", agent_ids: Array.from({ length: 65 }, (_, index) => String(index)) },
  };

  assert.deepEqual(readCards({ cards: [card] }), [card]);
  card.need.agent_ids.push("another");
  assert.equal(readCards({ cards: [card] })[0].kind, "unreadable");
});

test("an unreadable card does not copy unrelated fields", () => {
  const card = { id: "ask", kind: "key" };
  Object.defineProperty(card, "extra", { enumerable: true, get: () => assert.fail("read an unrelated field") });

  assert.equal(readCards({ cards: [card] })[0].kind, "unreadable");
});

test("a card with too many fields is refused before strict validation", () => {
  const card = Object.fromEntries(Array.from({ length: 17 }, (_, index) => [String(index), null]));

  assert.throws(() => readCards({ cards: [card] }), /does not understand/);
});

test("an answer sends eight attachments and refuses a ninth before sending", async (context) => {
  const send = context.mock.method(globalThis, "fetch", async () => Response.json({ recorded: true }));
  const client = createWorkspaceClient(OWNER);
  const answer = { kind: "custom", text: "See the files" } as const;
  const files = Array.from({ length: 8 }, (_, index) => String(index).repeat(64));

  await client.answerQuestion(QUESTION, answer, files);
  await assert.rejects(client.answerQuestion(QUESTION, answer, [...files, "8".repeat(64)]), /attachments/);
  assert.equal(send.mock.callCount(), 1);
});

test("new event cards use the same bounded owner inbox", () => {
  const cards = Array.from({ length: 64 }, (_, index) => ({ id: String(index), kind: "shipped", title: "Done", task_id: "t", created_at_ms: index }));

  assert.deepEqual(readCards({ cards }), cards);
  assert.throws(() => readCards({ cards: [...cards, { ...cards[0], id: "extra" }] }), /does not understand/);
});

test("range notes keep both lines and refuse more than 500 notes at a head", async (context) => {
  const note = { id: "n", path: "a.ts", line: 1, end_line: 3, text: "Check this", head: null, created_at_ms: 1 };
  const notes = Array(500).fill(note);
  context.mock.method(globalThis, "fetch", async () => Response.json({ notes }));
  const client = createProjectClient(OWNER);

  assert.deepEqual((await client.notes("p"))[0], note);
  notes.push(note);
  await assert.rejects(client.notes("p"), /does not understand/);
});
