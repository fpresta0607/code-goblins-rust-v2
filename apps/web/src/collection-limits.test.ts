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
const REQUESTS: readonly [string, number, (count: number) => unknown, () => Promise<unknown>][] = [
  ["connector calls", 200, (count) => ({ operations: Array(count).fill(CALL) }), () => createConnectionsClient(OWNER).calls("p")],
  ["phones", 1024, (count) => ({ listener: { port: 47100, origin: null, running: false }, push: { enabled: false }, devices: Array.from({ length: count }, (_, index) => ({ ...DEVICE, id: String(index) })) }), () => createPhoneClient(OWNER).phone()],
  ["history", 200, (count) => ({ commits: Array(count).fill(COMMIT), truncated: false }), () => createProjectClient(OWNER).history("p")],
  ["queue reasons", 64, (count) => ({ sessions: [{ ...SESSION, queue_reasons: Array(count).fill({ code: "busy", message: "Busy" }) }] }), () => createTerminalClient(OWNER).sessions()],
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
