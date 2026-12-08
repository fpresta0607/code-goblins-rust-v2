import assert from "node:assert/strict";
import test from "node:test";
import type { TerminalSession } from "../terminal-api.ts";
import { folderName, isOwnerTerminal, ownerTerminalId, ownerTerminals, sessionPhase, terminalLine, terminalSize, terminalTheme, type Attachment } from "./terminal-model.ts";

const PROJECTS = [
  { name: "Atlas", cwd: "/projects/atlas" },
  { name: "Studio", cwd: "/projects/studio" },
];

const session = (id: string, parts: Partial<TerminalSession> = {}): TerminalSession => ({
  id,
  cwd: "/projects/atlas",
  address: "terminal-address",
  launch_state: "running",
  queue_reasons: [],
  last_error: null,
  unresolved_operations: [],
  created_at_ms: 1,
  ...parts,
});

test("a terminal the owner starts is named so the shell can find it again", () => {
  const id = ownerTerminalId("1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed");
  assert.equal(id, "terminal-1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed");
  assert.ok(id.length <= 96);
  assert.equal(isOwnerTerminal(session(id)), true);
});

for (const id of ["chat-1", "takeover-1", "gate-1", "agent-sign-in-1", "ssh-1", "session-1", "api-cleanup", "terminalx-1"]) {
  test(`the session ${id} is not one of the owner's terminals`, () => {
    assert.equal(isOwnerTerminal(session(id)), false);
  });
}

const PHASES: readonly (readonly [string, string | null, string])[] = [
  ["queued", null, "starting"],
  ["launching", null, "starting"],
  ["running", null, "starting"],
  ["running", "terminal-address", "open"],
  ["uncertain", null, "uncertain"],
  ["cleanup_pending", "terminal-address", "ended"],
  ["finished", "terminal-address", "ended"],
  ["cancelled", null, "ended"],
  ["something_new", null, "uncertain"],
];

for (const [launchState, address, phase] of PHASES) {
  test(`a session ${launchState} ${address ? "with" : "without"} an address is ${phase}`, () => {
    assert.equal(sessionPhase(session("terminal-a", { launch_state: launchState, address })), phase);
  });
}

const FOLDERS: readonly (readonly [string, string])[] = [
  ["/projects/atlas", "Atlas"],
  ["/projects/studio", "Studio"],
  ["/home/owner/notes", "notes"],
  ["/home/owner/notes/", "notes"],
  ["C:\\work\\shop", "shop"],
  ["/", "/"],
];

for (const [cwd, name] of FOLDERS) {
  test(`the folder ${cwd} is called ${name}`, () => {
    assert.equal(folderName(cwd, PROJECTS), name);
  });
}

test("the owner's terminals are listed oldest first, numbered within a folder, without ended ones or anyone else's", () => {
  const rows = ownerTerminals(
    [
      session("terminal-c", { created_at_ms: 30 }),
      session("chat-1", { created_at_ms: 5 }),
      session("terminal-a", { created_at_ms: 10 }),
      session("terminal-b", { created_at_ms: 20, cwd: "/projects/studio", launch_state: "queued", address: null }),
      session("terminal-old", { created_at_ms: 1, launch_state: "finished" }),
      session("terminal-d", { created_at_ms: 40, launch_state: "uncertain", address: null }),
    ],
    PROJECTS,
  );
  assert.deepEqual(rows, [
    { id: "terminal-a", title: "Atlas", detail: "running" },
    { id: "terminal-b", title: "Studio", detail: "starting" },
    { id: "terminal-c", title: "Atlas 2", detail: "running" },
    { id: "terminal-d", title: "Atlas 3", detail: "uncertain" },
  ]);
});

const LIVE: Attachment = { status: "live" };
const OPENING: Attachment = { status: "opening" };
const LINES: readonly (readonly [string, TerminalSession | null | undefined, Attachment, boolean, ReturnType<typeof terminalLine>])[] = [
  ["a live screen", session("terminal-a"), LIVE, true, null],
  ["a live screen while a read fails", session("terminal-a"), LIVE, false, null],
  ["a watched screen", session("terminal-a"), { status: "watching" }, true, { text: "Watch only", tone: "muted", canReconnect: false }],
  ["an engine that went away", session("terminal-a"), { status: "detached" }, false, { text: "Engine offline", tone: "muted", canReconnect: false }],
  ["a list not read yet", undefined, OPENING, true, { text: "Opening terminal", tone: "muted", canReconnect: false }],
  ["a terminal the engine does not know", null, OPENING, true, { text: "Terminal not found", tone: "muted", canReconnect: false }],
  ["a waiting terminal", session("terminal-a", { launch_state: "queued", address: null }), OPENING, true, { text: "Starting", tone: "muted", canReconnect: false }],
  [
    "a terminal waiting for room",
    session("terminal-a", { launch_state: "queued", address: null, queue_reasons: [{ code: "memory_budget", message: "Waiting for 2 GiB of available capacity." }] }),
    OPENING,
    true,
    { text: "Waiting for 2 GiB of available capacity.", tone: "muted", canReconnect: false },
  ],
  ["an open terminal being reached", session("terminal-a"), OPENING, true, { text: "Opening terminal", tone: "muted", canReconnect: false }],
  ["a screen that lost its connection", session("terminal-a"), { status: "detached" }, true, { text: "Detached", tone: "muted", canReconnect: true }],
  ["a refused attachment", session("terminal-a"), { status: "refused", message: "terminal ticket expired" }, true, { text: "terminal ticket expired", tone: "danger", canReconnect: true }],
  ["a terminal that ended", session("terminal-a", { launch_state: "finished" }), { status: "detached" }, true, { text: "Terminal ended", tone: "muted", canReconnect: false }],
  ["a terminal that failed", session("terminal-a", { launch_state: "finished", last_error: "bash: not found" }), OPENING, true, { text: "bash: not found", tone: "danger", canReconnect: false }],
  ["a launch with an unknown outcome", session("terminal-a", { launch_state: "uncertain", address: null }), OPENING, true, { text: "Launch uncertain", tone: "danger", canReconnect: false }],
];

for (const [name, current, attachment, isReachable, expected] of LINES) {
  test(`${name} shows ${expected ? JSON.stringify(expected.text) : "no line"}`, () => {
    assert.deepEqual(terminalLine(current, attachment, isReachable), expected);
  });
}

const SIZES: readonly (readonly [{ cols: number; rows: number } | undefined, { cols: number; rows: number } | null])[] = [
  [{ cols: 80.6, rows: 24.2 }, { cols: 80, rows: 24 }],
  [{ cols: 5000, rows: 2000 }, { cols: 1000, rows: 1000 }],
  [{ cols: 1, rows: 24 }, null],
  [{ cols: 80, rows: 0 }, null],
  [{ cols: Number.NaN, rows: 24 }, null],
  [undefined, null],
];

for (const [proposed, expected] of SIZES) {
  test(`a proposed size ${JSON.stringify(proposed)} becomes ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(terminalSize(proposed), expected);
  });
}

test("the screen takes every color from the theme's tokens", () => {
  const asked: string[] = [];
  const theme = terminalTheme((name) => {
    asked.push(name);
    return `value-of-${name}`;
  });
  assert.equal(theme.background, "value-of---color-sunk");
  assert.equal(theme.foreground, "value-of---color-text");
  assert.equal(theme.red, "value-of---color-danger");
  assert.equal(theme.brightWhite, "value-of---color-text");
  assert.ok(Object.values(theme).every((value) => typeof value === "string" && value.startsWith("value-of---color-")));
  assert.ok(asked.every((name) => name.startsWith("--color-")));
});
