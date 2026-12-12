import test from "node:test";
import assert from "node:assert/strict";
import { ARCHIVE_LISTING, ARCHIVED_CHAT, ARCHIVED_CHAT_UNIT, FIXTURE_NOW } from "../gallery/settings-fixtures.ts";
import type { ArchivedUnit } from "../settings-api.ts";
import {
  EMPTY_ARCHIVE,
  archivedTitle,
  archiveDetail,
  archiveEntries,
  archiveName,
  canDeleteMonth,
  deleteConfirmText,
  isOpenUnit,
  kindsWithMore,
  monthTitle,
  turnLine,
  turnReply,
  turnText,
  withPage,
} from "./archive-rules.ts";

const unit = (kind: ArchivedUnit["kind"], id: string, settled_at_ms: number): ArchivedUnit => ({ kind, id, project_id: "atlas", settled_at_ms, month: "2026-11", bytes: 1_000 });

test("archived chats and CEO turns are listed together, newest first", () => {
  const { entries, hasMore } = archiveEntries(ARCHIVE_LISTING);
  assert.deepEqual(
    entries.map((entry) => entry.id),
    ["chat-moss-notes", "chat-pip-lint", "ceo--turn-000", "chat-loose"],
  );
  assert.equal(hasMore, false);
  assert.deepEqual(archiveEntries(EMPTY_ARCHIVE), { entries: [], hasMore: false });
});

test("a kind with more pages hides the other kind's older items until its next page arrives", () => {
  const listing = {
    chat: { units: [unit("chat", "c3", 30), unit("chat", "c2", 20)], next: "[20,\"c2\"]" },
    turns: { units: [unit("turns", "t25", 25), unit("turns", "t5", 5)], next: null },
  };
  const first = archiveEntries(listing);
  assert.deepEqual(
    first.entries.map((entry) => entry.id),
    ["c3", "t25", "c2"],
  );
  assert.equal(first.hasMore, true);
  assert.deepEqual(kindsWithMore(listing), ["chat"]);

  const next = withPage(listing, "chat", { units: [unit("chat", "c2", 20), unit("chat", "c1", 10)], next: null });
  assert.deepEqual(
    archiveEntries(next).entries.map((entry) => entry.id),
    ["c3", "t25", "c2", "c1", "t5"],
  );
  assert.equal(archiveEntries(next).hasMore, false);
});

test("a row names what was archived, its project, its date and its size", () => {
  assert.equal(archiveName(ARCHIVED_CHAT_UNIT), "Chat in atlas");
  assert.equal(archiveName({ ...ARCHIVED_CHAT_UNIT, project_id: "" }), "Chat");
  assert.equal(archiveName(unit("turns", "ceo--turn-000", 1)), "CEO chat");
  assert.equal(archiveDetail(ARCHIVED_CHAT_UNIT, "UTC"), "Nov 18, 2026, 1 MB");
  assert.equal(monthTitle("2026-11"), "November 2026");
});

test("an opened item is matched by kind and id", () => {
  assert.equal(isOpenUnit(ARCHIVED_CHAT_UNIT, { kind: "chat", id: ARCHIVED_CHAT_UNIT.id }), true);
  assert.equal(isOpenUnit(ARCHIVED_CHAT_UNIT, { kind: "turns", id: ARCHIVED_CHAT_UNIT.id }), false);
  assert.equal(isOpenUnit(ARCHIVED_CHAT_UNIT, null), false);
});

test("an opened chat is titled by its goblin's name, then its title, and CEO turns carry none", () => {
  assert.equal(archivedTitle(ARCHIVED_CHAT), "Pip");
  assert.equal(archivedTitle({ ...ARCHIVED_CHAT, record: { name: " ", spec: { title: "Lint fixes" } } }), "Lint fixes");
  assert.equal(archivedTitle({ ...ARCHIVED_CHAT, record: { chat_id: "ceo" } }), null);
});

test("each message shows its text and how and when its turn ended", () => {
  const [done, failed] = ARCHIVED_CHAT.turns;
  assert.equal(turnText(done), "Fix the lint warnings in the billing page and keep the tests passing");
  assert.equal(turnLine(done, "UTC"), "done, Nov 4, 2026, 12:00 PM");
  assert.equal(turnLine(failed, "UTC"), "failed, Nov 4, 2026, 1:00 PM");
  assert.equal(turnLine({ id: "t", state: "cancelled" }), "stopped");
  assert.equal(turnText({ id: "t", state: "completed", text: "  " }), null);
});

test("each message shows the agent's reply under it in order, with the engine's word on what was cut", () => {
  const [done, failed] = ARCHIVED_CHAT.turns;
  assert.deepEqual(turnReply(ARCHIVED_CHAT, done), { messages: ARCHIVED_CHAT.replies[0].messages, cut: null });
  assert.deepEqual(turnReply(ARCHIVED_CHAT, failed), { messages: [], cut: ARCHIVED_CHAT.replies[1].cut });
  assert.deepEqual(turnReply({ ...ARCHIVED_CHAT, replies: [{ turn_id: done.id, messages: ["  Done.\n", " "] }] }, done), { messages: ["Done."], cut: null });
  assert.equal(turnReply({ ...ARCHIVED_CHAT, replies: [{ turn_id: done.id, messages: [" "] }] }, done), null);
  assert.equal(turnReply({ ...ARCHIVED_CHAT, replies: [] }, done), null);
});

test("only months before the current one can be deleted, as the engine allows", () => {
  assert.equal(canDeleteMonth("2026-11", FIXTURE_NOW), true);
  assert.equal(canDeleteMonth("2026-12", FIXTURE_NOW), false);
  assert.equal(canDeleteMonth("2027-01", FIXTURE_NOW), false);
});

test("the delete confirmation says it is permanent and reaches every kind through that month", () => {
  const text = deleteConfirmText("2026-11");
  assert.equal(text.title, "Delete the archive through November 2026?");
  assert.equal(text.line, "Every chat, CEO turn and quest archived in November 2026 or earlier goes for good");
  assert.equal(text.label, "Delete archive through November 2026");
});
