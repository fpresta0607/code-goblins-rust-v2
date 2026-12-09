import assert from "node:assert/strict";
import test from "node:test";
import { MAX_FRAME_BYTES, MAX_SENT_BYTES, type BrowserMessage, type Driver } from "../browser-api.ts";
import { ApiError } from "../client.ts";
import type { Control } from "../ui/browser/browser-types.ts";
import { actingView, controlAfter, createBrowserLink, keyMessage, openTarget, pageLabel, pagePoint, pointerMessage, statusLine, ticketFailure, type BrowserStatus } from "./browser-model.ts";

const READY = { type: "ready", width: 800, height: 500 } as const;
const driver = (who: Driver["who"], change: Partial<Driver> = {}): Driver => ({ type: "driver", who, chat_id: "pip-chat", tool: null, refused: 0, ...change });
const CLICK = pointerMessage("down", { clientX: 10, clientY: 10, button: 0, buttons: 1, detail: 1, altKey: false, ctrlKey: false, metaKey: false, shiftKey: false }, { left: 0, top: 0, width: 800, height: 500 }, READY);
const KEY = keyMessage("down", { key: "a", code: "KeyA", altKey: false, ctrlKey: false, metaKey: false, shiftKey: false });

function linkWithLog() {
  const sent: BrowserMessage[] = [];
  const link = createBrowserLink((text) => sent.push(JSON.parse(text)));
  const types = () => sent.map((message) => message.type);
  return { link, sent, types };
}

function drivingLink() {
  const log = linkWithLog();
  log.link.receive(READY);
  log.link.take();
  log.link.receive(driver("owner"));
  log.sent.length = 0;
  return log;
}

const CONTROL_CASES: readonly (readonly [Control, Driver["who"], Control])[] = [
  ["watching", "goblin", "watching"],
  ["watching", "owner", "watching"],
  ["watching", "nobody", "watching"],
  ["asking", "goblin", "asking"],
  ["asking", "nobody", "asking"],
  ["asking", "owner", "driving"],
  ["driving", "owner", "driving"],
  ["driving", "goblin", "watching"],
  ["driving", "nobody", "watching"],
];

for (const [control, who, expected] of CONTROL_CASES) {
  test(`a tile ${control} that hears the ${who} drives is ${expected}`, () => {
    assert.equal(controlAfter(control, who), expected);
  });
}

test("no input leaves the tile while it watches or while it waits for the grant", () => {
  const { link, sent } = linkWithLog();
  link.receive(READY);
  link.receive(driver("goblin", { tool: "browser_click" }));
  link.input(CLICK);
  link.input(KEY);
  link.take();
  link.receive(driver("goblin", { tool: "browser_click" }));
  link.input(CLICK);
  link.input(KEY);
  assert.deepEqual(
    sent.map((message) => message.type),
    ["take"],
  );
  assert.equal(link.control, "asking");
});

test("input flows once the engine names the owner as the driver, and stops when it names someone else", () => {
  const { link, sent, types } = linkWithLog();
  link.receive(READY);
  link.take();
  link.receive(driver("owner"));
  link.input(CLICK);
  link.input(KEY);
  link.receive(driver("goblin"));
  link.input(CLICK);
  assert.deepEqual(types(), ["take", "pointer", "key"]);
  assert.deepEqual(sent[1], CLICK);
});

test("a viewer that never asked does not drive when another names the owner", () => {
  const { link, types } = linkWithLog();
  link.receive(READY);
  link.receive(driver("owner"));
  link.input(CLICK);
  assert.equal(link.control, "watching");
  assert.deepEqual(types(), []);
});

test("release hands back once and stops input at once", () => {
  const { link, types } = drivingLink();
  link.release();
  link.release();
  link.input(KEY);
  assert.deepEqual(types(), ["release"]);
  assert.equal(link.control, "watching");
});

test("taking control is asked for once while a request waits", () => {
  const { link, types } = linkWithLog();
  link.take();
  link.take();
  assert.deepEqual(types(), ["take"]);
});

test("a watching tile has nothing to release", () => {
  const { link, types } = linkWithLog();
  link.release();
  assert.deepEqual(types(), []);
});

test("a waiting request is withdrawn by release", () => {
  const { link, types } = linkWithLog();
  link.take();
  link.release();
  assert.deepEqual(types(), ["take", "release"]);
});

test("each painted frame is acknowledged once, and only after it is painted", () => {
  const { link, types } = linkWithLog();
  link.receive(READY);
  assert.equal(link.frame(1000), null);
  assert.deepEqual(types(), []);
  link.painted();
  assert.deepEqual(types(), ["ack"]);
  assert.equal(link.frame(1000), null);
  link.painted();
  assert.deepEqual(types(), ["ack", "ack"]);
});

test("a frame sent before the last one was acknowledged closes the page", () => {
  const { link, types } = linkWithLog();
  link.receive(READY);
  assert.equal(link.frame(1000), null);
  assert.equal(link.frame(1000), "Unexpected browser frame");
  assert.deepEqual(types(), []);
});

test("a frame before the page reports its size closes the page", () => {
  const { link } = linkWithLog();
  assert.equal(link.frame(1000), "Unexpected browser frame");
});

const FRAME_SIZES: readonly (readonly [number, string | null])[] = [
  [1, null],
  [MAX_FRAME_BYTES, null],
  [MAX_FRAME_BYTES + 1, "Frame too large"],
];

for (const [bytes, expected] of FRAME_SIZES) {
  test(`a frame of ${bytes} bytes is ${expected ?? "painted"}`, () => {
    const { link, types } = linkWithLog();
    link.receive(READY);
    assert.equal(link.frame(bytes), expected);
    assert.deepEqual(types(), []);
  });
}

const ADDRESSES: readonly (readonly [string, ReturnType<typeof openTarget>])[] = [
  ["http://localhost:3000", { kind: "open", address: "http://localhost:3000/" }],
  ["  https://example.org/docs?q=1  ", { kind: "open", address: "https://example.org/docs?q=1" }],
  ["HTTP://LOCALHOST:5173/app", { kind: "open", address: "http://localhost:5173/app" }],
  ["file:///etc/hosts", { kind: "refused", reason: "Files do not open here" }],
  ["FILE:///C:/Users/notes.txt", { kind: "refused", reason: "Files do not open here" }],
  ["javascript:alert(1)", { kind: "refused", reason: "Only http and https addresses open" }],
  ["data:text/html,<b>x</b>", { kind: "refused", reason: "Only http and https addresses open" }],
  ["chrome://settings", { kind: "refused", reason: "Only http and https addresses open" }],
  ["about:blank", { kind: "refused", reason: "Only http and https addresses open" }],
  ["ftp://example.org", { kind: "refused", reason: "Only http and https addresses open" }],
  ["localhost:3000", { kind: "refused", reason: "Only http and https addresses open" }],
  ["not an address", { kind: "refused", reason: "Only http and https addresses open" }],
  ["", { kind: "refused", reason: "Only http and https addresses open" }],
];

for (const [text, expected] of ADDRESSES) {
  test(`the address ${JSON.stringify(text)} is ${expected.kind}`, () => {
    assert.deepEqual(openTarget(text), expected);
  });
}

test("a refused address sends nothing and says why", () => {
  const { link, types } = drivingLink();
  assert.equal(link.open("file:///etc/hosts"), "Files do not open here");
  assert.deepEqual(types(), []);
});

test("an allowed address is opened while driving", () => {
  const { link, sent } = drivingLink();
  assert.equal(link.open("http://localhost:3000/dashboard"), null);
  assert.deepEqual(sent, [{ type: "open", address: "http://localhost:3000/dashboard" }]);
});

test("no address is opened before the grant", () => {
  const { link, types } = linkWithLog();
  link.take();
  assert.equal(link.open("http://localhost:3000"), null);
  assert.deepEqual(types(), ["take"]);
});

test("a message is sent only while it fits in 4 KiB", () => {
  const { link, sent } = drivingLink();
  const fits = (length: number) => `http://localhost/${"a".repeat(length)}`;
  const overhead = JSON.stringify({ type: "open", address: fits(0) }).length;
  assert.equal(link.open(fits(MAX_SENT_BYTES - overhead)), null);
  assert.equal(link.open(fits(MAX_SENT_BYTES - overhead + 1)), "Address too long");
  assert.equal(sent.length, 1);
  assert.equal(JSON.stringify(sent[0]).length, MAX_SENT_BYTES);
});

test("the 4 KiB bound counts bytes, not characters", () => {
  const { link, types } = drivingLink();
  link.input({ ...KEY, text: "é".repeat(MAX_SENT_BYTES / 2) });
  assert.deepEqual(types(), []);
});

const BOX = { left: 100, top: 50, width: 400, height: 250 };
const POINTS: readonly (readonly [number, number, { x: number; y: number }])[] = [
  [100, 50, { x: 0, y: 0 }],
  [300, 175, { x: 400, y: 250 }],
  [500, 300, { x: 799, y: 499 }],
  [150.4, 62.6, { x: 101, y: 25 }],
  [20, 400, { x: 0, y: 499 }],
  [900, -10, { x: 799, y: 0 }],
];

for (const [clientX, clientY, expected] of POINTS) {
  test(`a pointer at ${clientX},${clientY} on a 400 by 250 picture lands at ${expected.x},${expected.y} on the 800 by 500 page`, () => {
    assert.deepEqual(pagePoint(clientX, clientY, BOX, READY), expected);
  });
}

const NO_KEYS = { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false };

test("a press carries the page point, the button, the click count and the held keys", () => {
  const message = pointerMessage("down", { clientX: 300, clientY: 175, button: 2, buttons: 2, detail: 1, ...NO_KEYS, ctrlKey: true, shiftKey: true }, BOX, READY);
  assert.deepEqual(message, { type: "pointer", action: "down", x: 400, y: 250, button: "right", clicks: 1, delta_x: 0, delta_y: 0, modifiers: 10 });
});

test("a double click reports two clicks", () => {
  assert.equal(pointerMessage("up", { clientX: 300, clientY: 175, button: 0, buttons: 0, detail: 2, ...NO_KEYS }, BOX, READY).clicks, 2);
});

test("a move names the held button and no clicks", () => {
  const message = pointerMessage("move", { clientX: 300, clientY: 175, button: 0, buttons: 1, detail: 0, ...NO_KEYS }, BOX, READY);
  assert.equal(message.button, "left");
  assert.equal(message.clicks, 0);
  assert.equal(pointerMessage("move", { clientX: 300, clientY: 175, button: 0, buttons: 0, detail: 0, ...NO_KEYS }, BOX, READY).button, "none");
});

test("a wheel turn is scaled to the page like the pointer", () => {
  const message = pointerMessage("wheel", { clientX: 300, clientY: 175, button: 0, buttons: 0, detail: 0, ...NO_KEYS }, BOX, READY, { x: 10, y: -60 });
  assert.equal(message.delta_x, 20);
  assert.equal(message.delta_y, -120);
});

const KEYS: readonly (readonly [string, Parameters<typeof keyMessage>[1], string, number])[] = [
  ["a letter", { key: "a", code: "KeyA", ...NO_KEYS }, "a", 0],
  ["a capital", { key: "A", code: "KeyA", ...NO_KEYS, shiftKey: true }, "A", 8],
  ["Enter", { key: "Enter", code: "Enter", ...NO_KEYS }, "\r", 0],
  ["an arrow", { key: "ArrowLeft", code: "ArrowLeft", ...NO_KEYS }, "", 0],
  ["a shortcut", { key: "a", code: "KeyA", ...NO_KEYS, ctrlKey: true }, "", 2],
  ["a command", { key: "c", code: "KeyC", ...NO_KEYS, metaKey: true }, "", 4],
  ["an accent", { key: "é", code: "Digit2", ...NO_KEYS, altKey: true }, "é", 1],
];

for (const [name, event, text, modifiers] of KEYS) {
  test(`${name} pressed types ${JSON.stringify(text)} with modifiers ${modifiers}`, () => {
    assert.deepEqual(keyMessage("down", event), { type: "key", action: "down", key: event.key, code: event.code, text, modifiers });
  });
}

test("a key let go types nothing", () => {
  assert.equal(keyMessage("up", { key: "a", code: "KeyA", ...NO_KEYS }).text, "");
});

const PIP = { name: "Pip", persona: "builder", state: "working" } as const;
const goblinFor = (chatId: string) => (chatId === "pip-chat" ? PIP : null);

test("a goblin at work is named with what it is doing", () => {
  assert.deepEqual(actingView(driver("goblin", { tool: "browser_click" }), goblinFor), {
    lead: { kind: "goblin", persona: "builder", state: "working" },
    text: "Pip is driving",
    detail: "Click",
  });
});

test("a goblin between calls is named without a call", () => {
  assert.deepEqual(actingView(driver("goblin"), goblinFor), { lead: { kind: "goblin", persona: "builder", state: "working" }, text: "Pip is driving", detail: null });
});

test("a goblin the crew does not know shows as the neutral goblin", () => {
  assert.deepEqual(actingView(driver("goblin", { chat_id: "gone", tool: "browser_take_screenshot" }), goblinFor), {
    lead: { kind: "goblin", persona: "general", state: "idle" },
    text: "A goblin is driving",
    detail: "Take screenshot",
  });
});

const OWNER_CASES: readonly (readonly [Partial<Driver>, string])[] = [
  [{ refused: 0 }, "Goblin calls are refused"],
  [{ refused: 1 }, "1 call from Pip refused"],
  [{ refused: 3 }, "3 calls from Pip refused"],
  [{ refused: 2, chat_id: null }, "2 goblin calls refused"],
];

for (const [change, detail] of OWNER_CASES) {
  test(`the owner driving with ${JSON.stringify(change)} reads ${detail}`, () => {
    assert.deepEqual(actingView(driver("owner", change), goblinFor), { lead: { kind: "icon", icon: "key" }, text: "You are in control", detail });
  });
}

test("nobody driving says so", () => {
  assert.deepEqual(actingView(driver("nobody", { chat_id: null }), goblinFor), { lead: { kind: "icon", icon: "globe" }, text: "Nobody is acting", detail: null });
});

test("the page's text alternative names the address and who is acting", () => {
  const acting = actingView(driver("goblin", { tool: "browser_type" }), goblinFor);
  assert.equal(pageLabel("http://localhost:3000/login", acting), "Page http://localhost:3000/login, Pip is driving, Type");
  assert.equal(pageLabel("", actingView(driver("nobody"), goblinFor)), "Page, Nobody is acting");
  assert.equal(pageLabel("http://localhost:3000/", null), "Page http://localhost:3000/");
});

const LINES: readonly (readonly [BrowserStatus, ReturnType<typeof statusLine>])[] = [
  [{ kind: "opening" }, { kind: "loading" }],
  [{ kind: "live" }, null],
  [{ kind: "unserved" }, { kind: "note", text: "The browser is not reported yet", canReconnect: false }],
  [{ kind: "stopped" }, { kind: "note", text: "No browser running", canReconnect: true }],
  [{ kind: "closed", reason: "the session ended" }, { kind: "note", text: "Browser closed: the session ended", canReconnect: true }],
  [{ kind: "closed", reason: "" }, { kind: "note", text: "Browser closed", canReconnect: true }],
  [{ kind: "lost" }, { kind: "note", text: "Disconnected", canReconnect: true }],
  [{ kind: "refused", message: "Frame too large" }, { kind: "error", text: "Frame too large", canReconnect: true }],
];

for (const [status, expected] of LINES) {
  test(`the ${status.kind} browser shows ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(statusLine(status), expected);
  });
}

const FAILURES: readonly (readonly [string, unknown, BrowserStatus])[] = [
  ["404", new ApiError("not found", 404), { kind: "unserved" }],
  ["405", new ApiError("", 405), { kind: "unserved" }],
  ["501", new ApiError("", 501), { kind: "unserved" }],
  ["409", new ApiError("no browser is running", 409), { kind: "stopped" }],
  ["500", new ApiError("the engine failed", 500), { kind: "refused", message: "the engine failed" }],
  ["no answer", new TypeError("Failed to fetch"), { kind: "refused", message: "Failed to fetch" }],
];

for (const [name, error, expected] of FAILURES) {
  test(`a ticket that fails with ${name} shows the browser ${expected.kind}`, () => {
    assert.deepEqual(ticketFailure(error), expected);
  });
}
