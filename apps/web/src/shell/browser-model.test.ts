import assert from "node:assert/strict";
import test from "node:test";
import { MAX_FRAME_BYTES, MAX_SENT_BYTES, type BrowserMessage, type BrowserNotice, type BrowserTab, type Driver, type PageState } from "../browser-api.ts";
import type { Site, SiteList } from "../browser-sites.ts";
import { ApiError } from "../client.ts";
import type { Control } from "../ui/browser/browser-types.ts";
import {
  actingView,
  addressMark,
  controlAfter,
  createBrowserLink,
  cutText,
  keyMessage,
  pageLabel,
  pagePoint,
  pointerMessage,
  shownAddress,
  siteCards,
  statusLine,
  tabOwner,
  tabRows,
  ticketFailure,
  type BrowserStatus,
} from "./browser-model.ts";

const READY = { type: "ready", width: 800, height: 500 } as const;
const PIP_TAB: BrowserTab = { id: "pip-1", owner: "goblin", chat_id: "pip-chat", title: "Sign in", address: "http://localhost:3000/login" };
const MY_TAB: BrowserTab = { id: "you-1", owner: "you", chat_id: null, title: "Atlas", address: "http://localhost:3000/" };
const tabsShowing = (shown: string, tabs: readonly BrowserTab[] = [PIP_TAB, MY_TAB]): BrowserNotice => ({ type: "tabs", tabs: [...tabs], shown });
const pageOf = (tab: BrowserTab, change: Partial<PageState> = {}): PageState => ({
  type: "page",
  tab: tab.id,
  address: tab.address,
  can_back: true,
  can_forward: true,
  local: true,
  started_by_chat_id: null,
  ...change,
});
const driver = (who: Driver["who"], change: Partial<Driver> = {}): Driver => ({ type: "driver", tab: PIP_TAB.id, who, chat_id: "pip-chat", tool: null, refused: 0, ...change });
const NO_KEYS = { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false };
const CLICK = pointerMessage("down", { clientX: 10, clientY: 10, button: 0, buttons: 1, detail: 1, ...NO_KEYS }, { left: 0, top: 0, width: 800, height: 500 }, READY);
const KEY = keyMessage("down", { key: "a", code: "KeyA", ...NO_KEYS });

function linkShowing(shown: string, tabs: readonly BrowserTab[] = [PIP_TAB, MY_TAB]) {
  const sent: BrowserMessage[] = [];
  const link = createBrowserLink((text) => sent.push(JSON.parse(text)));
  link.receive(READY);
  link.receive(tabsShowing(shown, tabs));
  for (const tab of tabs) link.receive(pageOf(tab));
  link.receive(driver("goblin", { tool: "browser_click" }));
  const types = () => sent.map((message) => message.type);
  return { link, sent, types };
}

function drivingLink() {
  const log = linkShowing(PIP_TAB.id);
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

test("the owner's tab navigates without control", () => {
  const { link, sent } = linkShowing(MY_TAB.id);
  link.go("back");
  link.go("forward");
  link.go("reload");
  assert.equal(link.open("  http://localhost:3000/settings  "), null);
  link.input(CLICK);
  link.input(KEY);
  assert.deepEqual(sent, [{ type: "go", to: "back" }, { type: "go", to: "forward" }, { type: "go", to: "reload" }, { type: "open", address: "http://localhost:3000/settings" }, CLICK, KEY]);
  assert.equal(link.view().control, "watching");
  assert.equal(link.view().canNavigate, true);
});

test("the owner's tab is never taken, it is already his", () => {
  const { link, types } = linkShowing(MY_TAB.id);
  link.take();
  assert.deepEqual(types(), []);
});

test("a goblin's tab navigates only while driving", () => {
  const { link, sent, types } = linkShowing(PIP_TAB.id);
  link.go("back");
  link.go("reload");
  assert.equal(link.open("http://localhost:3000/admin"), null);
  link.input(CLICK);
  link.input(KEY);
  assert.deepEqual(types(), [], "nothing leaves while the owner watches");
  assert.equal(link.view().canNavigate, false);
  link.take();
  link.go("back");
  link.input(KEY);
  assert.deepEqual(types(), ["take"], "nothing leaves while the grant is awaited");
  link.receive(driver("owner"));
  assert.equal(link.view().canNavigate, true);
  link.go("back");
  link.open("http://localhost:3000/admin");
  link.input(KEY);
  assert.deepEqual(sent.slice(1), [{ type: "go", to: "back" }, { type: "open", address: "http://localhost:3000/admin" }, KEY]);
  link.receive(driver("goblin", { tool: "browser_type" }));
  link.go("forward");
  assert.equal(sent.length, 4, "a goblin that takes the tab back stops the owner's navigation");
});

test("Open in my tab copies the address", () => {
  const { link, sent } = linkShowing(PIP_TAB.id);
  link.receive(pageOf(PIP_TAB, { address: "http://localhost:3000/login?next=%2Fbilling" }));
  assert.equal(link.openInMyTab(), null);
  assert.deepEqual(sent, [{ type: "tab", action: "new", address: "http://localhost:3000/login?next=%2Fbilling" }]);
  assert.equal(link.view().control, "watching", "copying the address takes no control");
});

test("Open in my tab copies the tab's address before its page reports one", () => {
  const sent: BrowserMessage[] = [];
  const link = createBrowserLink((text) => sent.push(JSON.parse(text)));
  link.receive(tabsShowing(PIP_TAB.id));
  link.openInMyTab();
  assert.deepEqual(sent, [{ type: "tab", action: "new", address: PIP_TAB.address }]);
});

test("Open in my tab does nothing in the owner's own tab", () => {
  const { link, types } = linkShowing(MY_TAB.id);
  assert.equal(link.openInMyTab(), null);
  assert.deepEqual(types(), []);
});

test("a fifth tab of the owner's is not asked for", () => {
  const mine = Array.from({ length: 4 }, (_, index) => ({ ...MY_TAB, id: `you-${index}` }));
  const { link, types } = linkShowing(PIP_TAB.id, [PIP_TAB, ...mine]);
  assert.equal(link.openInMyTab(), "Four of your tabs are open");
  assert.equal(link.newTab(), "Four of your tabs are open");
  assert.deepEqual(types(), []);
});

test("a new tab is asked for with or without an address", () => {
  const { link, sent } = linkShowing(MY_TAB.id);
  assert.equal(link.newTab(), null);
  assert.equal(link.newTab("http://localhost:4100/"), null);
  assert.deepEqual(sent, [
    { type: "tab", action: "new" },
    { type: "tab", action: "new", address: "http://localhost:4100/" },
  ]);
});

test("an address typed with no tab open opens a tab of the owner's", () => {
  const sent: BrowserMessage[] = [];
  const link = createBrowserLink((text) => sent.push(JSON.parse(text)));
  link.receive({ type: "tabs", tabs: [], shown: null });
  assert.equal(link.open("http://localhost:3000/"), null);
  assert.deepEqual(sent, [{ type: "tab", action: "new", address: "http://localhost:3000/" }]);
});

test("switching tabs asks for the tab, and a listed one only", () => {
  const { link, sent } = linkShowing(PIP_TAB.id);
  link.showTab(MY_TAB.id);
  link.showTab(PIP_TAB.id);
  link.showTab("gone");
  assert.deepEqual(sent, [{ type: "tab", action: "show", tab: MY_TAB.id }]);
});

test("only the owner's own tab is closed from the tile", () => {
  const { link, sent } = linkShowing(PIP_TAB.id);
  link.closeTab(PIP_TAB.id);
  link.closeTab(MY_TAB.id);
  assert.deepEqual(sent, [{ type: "tab", action: "close", tab: MY_TAB.id }]);
});

test("control ends when another tab is shown", () => {
  const { link, types } = drivingLink();
  link.receive(tabsShowing(MY_TAB.id));
  assert.deepEqual(types(), ["release"]);
  assert.equal(link.view().control, "watching");
  link.receive(tabsShowing(PIP_TAB.id));
  assert.equal(link.view().canNavigate, false, "coming back to the goblin's tab starts by watching");
});

test("a goblin acting in another tab does not change control of the shown one", () => {
  const { link } = drivingLink();
  const second = { ...PIP_TAB, id: "pip-2" };
  link.receive(tabsShowing(PIP_TAB.id, [PIP_TAB, second, MY_TAB]));
  link.receive(driver("goblin", { tab: second.id, tool: "browser_click" }));
  assert.equal(link.view().control, "driving");
  assert.equal(link.view().driver?.who, "owner");
});

test("the view follows the shown tab's page and driver", () => {
  const { link } = linkShowing(PIP_TAB.id);
  link.receive(pageOf(MY_TAB, { address: "http://localhost:3000/settings", can_back: false }));
  assert.equal(link.view().page?.address, PIP_TAB.address);
  assert.equal(link.view().driver?.tool, "browser_click");
  link.receive(tabsShowing(MY_TAB.id));
  assert.equal(link.view().page?.address, "http://localhost:3000/settings");
  assert.equal(link.view().page?.can_back, false);
  assert.equal(link.view().driver, null);
  assert.equal(link.view().ownTabCount, 1);
});

test("a closed tab's page is forgotten", () => {
  const { link } = linkShowing(PIP_TAB.id);
  link.receive(tabsShowing(PIP_TAB.id, [PIP_TAB]));
  link.receive(tabsShowing(MY_TAB.id, [PIP_TAB, MY_TAB]));
  assert.equal(link.view().page, null);
});

test("taking control is asked for once while a request waits", () => {
  const { link, types } = linkShowing(PIP_TAB.id);
  link.take();
  link.take();
  assert.deepEqual(types(), ["take"]);
});

test("a viewer that never asked does not drive when another names the owner", () => {
  const { link, types } = linkShowing(PIP_TAB.id);
  link.receive(driver("owner"));
  link.input(CLICK);
  assert.equal(link.view().control, "watching");
  assert.deepEqual(types(), []);
});

test("release hands back once and stops input at once", () => {
  const { link, types } = drivingLink();
  link.release();
  link.release();
  link.input(KEY);
  assert.deepEqual(types(), ["release"]);
  assert.equal(link.view().control, "watching");
});

test("a waiting request is withdrawn by release", () => {
  const { link, types } = linkShowing(PIP_TAB.id);
  link.take();
  link.release();
  assert.deepEqual(types(), ["take", "release"]);
});

test("each painted frame is acknowledged once, and only after it is painted", () => {
  const { link, types } = linkShowing(PIP_TAB.id);
  assert.equal(link.frame(1000), null);
  assert.deepEqual(types(), []);
  link.painted();
  assert.deepEqual(types(), ["ack"]);
  assert.equal(link.frame(1000), null);
  link.painted();
  assert.deepEqual(types(), ["ack", "ack"]);
});

test("a frame sent before the last one was acknowledged closes the page", () => {
  const { link } = linkShowing(PIP_TAB.id);
  assert.equal(link.frame(1000), null);
  assert.equal(link.frame(1000), "Unexpected browser frame");
});

test("a frame before the page reports its size closes the page", () => {
  const link = createBrowserLink(() => undefined);
  assert.equal(link.frame(1000), "Unexpected browser frame");
});

const FRAME_SIZES: readonly (readonly [number, string | null])[] = [
  [1, null],
  [MAX_FRAME_BYTES, null],
  [MAX_FRAME_BYTES + 1, "Frame too large"],
];

for (const [bytes, expected] of FRAME_SIZES) {
  test(`a frame of ${bytes} bytes is ${expected ?? "painted"}`, () => {
    const { link, types } = linkShowing(PIP_TAB.id);
    assert.equal(link.frame(bytes), expected);
    assert.deepEqual(types(), []);
  });
}

const TYPED: readonly (readonly [string, string])[] = [
  ["http://localhost:3000", "http://localhost:3000"],
  ["  https://example.org/docs?q=1  ", "https://example.org/docs?q=1"],
  ["file:///etc/hosts", "file:///etc/hosts"],
  ["localhost:3000", "localhost:3000"],
  ["javascript:alert(1)", "javascript:alert(1)"],
];

for (const [typed, address] of TYPED) {
  test(`${JSON.stringify(typed)} typed in the owner's tab is sent for the engine to decide`, () => {
    const { link, sent } = linkShowing(MY_TAB.id);
    assert.equal(link.open(typed), null);
    assert.deepEqual(sent, [{ type: "open", address }]);
  });
}

test("an empty address sends nothing", () => {
  const { link, types } = linkShowing(MY_TAB.id);
  assert.equal(link.open("   "), null);
  assert.deepEqual(types(), []);
});

test("a message is sent only while it fits in 4 KiB", () => {
  const { link, sent } = linkShowing(MY_TAB.id);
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
const MOSS = { name: "Moss", persona: "reviewer", state: "idle" } as const;
const goblinFor = (chatId: string) => (chatId === "pip-chat" ? PIP : chatId === "moss-chat" ? MOSS : null);

test("a goblin at work is named with what it is doing", () => {
  assert.deepEqual(actingView(driver("goblin", { tool: "browser_click" }), goblinFor), {
    lead: { kind: "goblin", persona: "builder", state: "working" },
    text: "Pip is driving",
    detail: "Click",
  });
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

test("a goblin's tab names its goblin when idle", () => {
  const idle = { ...PIP, state: "idle" } as const;
  assert.deepEqual(tabOwner(PIP_TAB, () => idle), { kind: "goblin", name: "Pip", persona: "builder", state: "idle" });
  assert.deepEqual(tabOwner({ ...PIP_TAB, chat_id: "gone" }, goblinFor), { kind: "goblin", name: "A goblin", persona: "general", state: "idle" });
  assert.deepEqual(tabOwner(MY_TAB, goblinFor), { kind: "you" });
});

test("the tab list names each tab's owner, cuts long titles and falls back to the address", () => {
  const long = { ...PIP_TAB, id: "pip-2", chat_id: "moss-chat", title: `<b>${"Reset ".repeat(20)}</b>` };
  const blank = { ...MY_TAB, title: "" };
  assert.deepEqual(tabRows([PIP_TAB, long, blank], blank.id, goblinFor), [
    { id: "pip-1", title: "Sign in", address: "http://localhost:3000/login", owner: { kind: "goblin", ...PIP }, isShown: false },
    { id: "pip-2", title: cutText(long.title, 64), address: long.address, owner: { kind: "goblin", ...MOSS }, isShown: false },
    { id: "you-1", title: "http://localhost:3000/", address: "http://localhost:3000/", owner: { kind: "you" }, isShown: true },
  ]);
});

test("an unlisted loopback address is marked", () => {
  assert.equal(addressMark(pageOf(MY_TAB, { address: "http://127.0.0.1:5173/", local: false })), "Not a site of this project");
  assert.equal(addressMark(pageOf(MY_TAB, { local: true })), null);
  assert.equal(addressMark(pageOf(MY_TAB, { address: "https://example.org/", local: null })), null);
  assert.equal(addressMark(null), null);
});

test("the page's text alternative names the address, the tab's owner and who is acting", () => {
  const acting = actingView(driver("goblin", { tool: "browser_type" }), goblinFor);
  assert.equal(pageLabel("http://localhost:3000/login", tabOwner(PIP_TAB, goblinFor), acting), "Page http://localhost:3000/login in Pip's tab, Pip is driving, Type");
  assert.equal(pageLabel("http://localhost:3000/", { kind: "you" }, null), "Page http://localhost:3000/ in your tab");
  assert.equal(pageLabel("", { kind: "you" }, null), "Page in your tab");
});

const CUTS: readonly (readonly [string, number, string])[] = [
  ["Atlas", 8, "Atlas"],
  ["12345678", 8, "12345678"],
  ["123456789", 8, "1234567…"],
  ["🦊🦊🦊🦊🦊", 3, "🦊🦊…"],
];

for (const [text, max, expected] of CUTS) {
  test(`${JSON.stringify(text)} cut to ${max} reads ${JSON.stringify(expected)}`, () => {
    assert.equal(cutText(text, max), expected);
  });
}

const ADDRESS_CUTS: readonly (readonly [string, number, string])[] = [
  ["http://localhost:3000/", 40, "http://localhost:3000/"],
  ["http://localhost:3000/a/very/long/path", 30, "http://localhost:3000/a/very/…"],
  ["http://a-very-long-host-name.localhost:3000/path", 20, "http://a-very-long-host-name.localhost:3000…"],
];

for (const [address, max, expected] of ADDRESS_CUTS) {
  test(`${address} shown in ${max} keeps its scheme, host and port`, () => {
    assert.equal(shownAddress(address, max), expected);
  });
}

const SITE: Site = {
  id: "site-atlas",
  project_id: "atlas",
  quest_id: null,
  address: "http://localhost:3000/",
  name: "Atlas",
  name_from: "profile",
  started_by: { kind: "goblin", id: "pip-chat" },
  goblins: ["pip-chat", "moss-chat", "gone-chat"],
  answers: true,
  checked_at_ms: Date.UTC(2026, 11, 9, 10, 44),
  picture: { sha256: "a".repeat(64), width: 640, height: 400, taken_at_ms: Date.UTC(2026, 11, 9, 10, 40) },
};
const listOf = (...sites: Site[]): SiteList => ({ scannedAtMs: Date.UTC(2026, 11, 9, 10, 45), isTruncated: false, sites });
const projectName = (id: string) => (id === "atlas" ? "Atlas" : id);
const cardsOf = (...sites: Site[]) => siteCards(listOf(...sites), projectName, goblinFor, "UTC");

test("a site's card names the site, its project, its goblins and when it was pictured", () => {
  assert.deepEqual(cardsOf(SITE), [
    {
      id: "site-atlas",
      name: "Atlas",
      project: "Atlas",
      goblins: [PIP, MOSS],
      isAnswering: true,
      when: "Captured 10:40 AM",
      label: "Atlas, Atlas, Pip and Moss, Captured 10:40 AM",
      pictureDigest: "a".repeat(64),
    },
  ]);
});

test("a site that does not answer keeps its dimmed picture", () => {
  const [card] = cardsOf({ ...SITE, answers: false });
  assert.equal(card.isAnswering, false);
  assert.equal(card.pictureDigest, SITE.picture?.sha256);
  assert.equal(card.when, "Not answering since 10:44 AM");
});

test("a site not checked yet is shown as answering", () => {
  assert.equal(cardsOf({ ...SITE, answers: null })[0].isAnswering, true);
});

test("a long name is cut and kept as text", () => {
  const name = `<img src=x onerror=alert(1)>${"Billing ".repeat(30)}`;
  const [card] = cardsOf({ ...SITE, name, name_from: "page" });
  assert.equal(card.name, cutText(name, 64));
  assert.equal(Array.from(card.name).length, 64);
  assert.ok(card.name.startsWith("<img src=x"));
});

test("a site with no name shows its address", () => {
  const [card] = cardsOf({ ...SITE, name: null, name_from: null, address: "http://localhost:4100/", picture: null, goblins: [] });
  assert.equal(card.name, "http://localhost:4100/");
  assert.equal(card.when, null);
  assert.equal(card.label, "http://localhost:4100/, Atlas");
});

test("another project's site names that project", () => {
  assert.equal(cardsOf({ ...SITE, project_id: "studio" })[0].project, "studio");
});

test("at most 24 cards are shown, in the engine's order", () => {
  const sites = Array.from({ length: 30 }, (_, index) => ({ ...SITE, id: `site-${index}` }));
  const cards = cardsOf(...sites);
  assert.equal(cards.length, 24);
  assert.deepEqual(
    cards.slice(0, 2).map((card) => card.id),
    ["site-0", "site-1"],
  );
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
