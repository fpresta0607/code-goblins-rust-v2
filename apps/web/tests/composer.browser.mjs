import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { LONG_PASTE_BYTES, MAX_ATTACHMENTS } from "../src/chat-attachments.ts";
import { DRAFT_STORAGE_KEY } from "../src/chat-drafts.ts";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };

const fixture = createFixtureController();
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.nextTurnState = "running";
fixture.isScriptingTurns = true;

const ownerTurn = (id, text, state = "completed") => ({ id, session_id: "api-cleanup", state, text, created_at_ms: 1, updated_at_ms: 1 });
const ceoChat = {
  id: "ceo-chat",
  title: "Goblin CEO",
  kind: "claude_code",
  cwd: "/projects/atlas",
  model: null,
  created_at_ms: 1,
  updated_at_ms: 2,
  turns: [ownerTurn("ceo-1", "Fix the failing login tests on atlas."), ownerTurn("ceo-2", "Then run the whole suite\nand report back.")],
  takeovers: [],
};
const pipTurn = ownerTurn("pip-turn", "Fix the failing login tests.", "running");
const pipChat = {
  id: "pip-chat",
  title: "Implement login fix",
  kind: "pi",
  cwd: "/projects/atlas",
  model: null,
  created_at_ms: 3,
  updated_at_ms: 4,
  turns: [pipTurn],
  takeovers: [],
  live_steering: { turn_id: pipTurn.id, available: true, operations: [] },
};
fixture.turnEvents.set(pipTurn.id, [
  { seq: 1, turn_id: pipTurn.id, kind: "message", text: ["Which first?", "```goblin-ui", JSON.stringify({ version: 1, kind: "choice", title: "Next step", options: ["Rerun the suite", "!rm -rf build"] }), "```"].join("\n"), data: {}, created_at_ms: 1 },
]);
fixture.chats.push(ceoChat, pipChat);
fixture.ceoFixture = { project_id: "atlas", chat_id: ceoChat.id };
fixture.tasks.push({
  id: "login-quest",
  project_id: "atlas",
  title: "Login tests",
  state: "implementing",
  worktree: null,
  worktree_project_id: "atlas-worktree",
  steps: [{ id: "implement", kind: "implement", state: "running", chat_id: pipChat.id }],
  repairs_used: 0,
  repairs_by_signature: {},
  freshness_restarts: 0,
  cleanup: "retained",
  created_at_ms: 3,
  updated_at_ms: 4,
});

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
const fileReads = [];
page.on("request", (request) => {
  if (new URL(request.url()).pathname.endsWith("/files")) fileReads.push(request.url());
});
await fixture.install(page);

const posts = (suffix) => fixture.requests.filter((request) => request.path.endsWith(suffix));
const storedDrafts = async () => fixture.keptEntries("draft.");
const browserCopy = (key) => page.evaluate((stored) => localStorage.getItem(stored), key);
const crew = page.getByRole("complementary", { name: "Crew" });
const ceo = page.getByRole("region", { name: "CEO", exact: true });
const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
const dockField = ceo.getByRole("textbox", { name: "Tell the CEO", exact: true });
const pipTile = page.getByRole("region", { name: "Login tests", exact: true });
const pipField = pipTile.getByRole("textbox", { name: "Message Builder", exact: true });
const files = page.getByRole("listbox", { name: "Files", exact: true });

const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
const review = async (name, again = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await again(label);
      await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
        await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
      });
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${label}: no sideways scroll`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
};

const reviewPhonePane = async (name, again = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await page.setViewportSize(PHONE);
    await expect(crew).toHaveCount(0);
    const banner = page.getByRole("banner");
    await banner.waitFor();
    if (!(await banner.textContent()).includes("Login tests")) await page.getByRole("button", { name: /^Login tests,/ }).click();
    await expect(banner).toContainText("Login tests");
    await again("pane");
    await page.mouse.move(0, 0);
    await settle();
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} phone pane: ${rule}`);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} phone pane: no sideways scroll`);
    if (output) await page.screenshot({ path: path.join(output, `${name}-${theme}-phone-pane.png`) });
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
  await pipTile.waitFor();
};

try {
  await page.goto(origin);
  await heroField.waitFor();

  await heroField.pressSequentially("!ls");
  await expect(page.getByRole("button", { name: "Run", exact: true }), "Home's key reads Run for a command").toBeEnabled();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveCount(0);
  await heroField.fill("Draft for later");
  await page.reload();
  await expect(heroField).toHaveValue("Draft for later");
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  await pipField.fill("Pip's own draft");
  await page.reload();
  await expect(pipField).toHaveValue("Pip's own draft");
  await expect(dockField).toHaveValue("Draft for later");
  await expect.poll(storedDrafts, { message: "the engine keeps both drafts" }).toEqual([["ceo-chat", "Draft for later"], ["pip-chat", "Pip's own draft"]]);
  assert.equal(await browserCopy(DRAFT_STORAGE_KEY), null, "no draft sits in browser storage");
  await pipField.fill("");
  await expect.poll(storedDrafts, { message: "a cleared draft leaves the engine" }).toEqual([["ceo-chat", "Draft for later"]]);
  await dockField.press("Enter");
  await ceo.getByText("Draft for later").waitFor();
  await expect(dockField).toHaveValue("");
  await expect.poll(storedDrafts, { message: "a sent draft leaves the engine" }).toEqual([]);
  await page.reload();
  await expect(dockField).toHaveValue("");

  const sentBeforeRecall = fixture.requests.length;
  await dockField.press("ArrowUp");
  await expect(dockField).toHaveValue("Draft for later");
  await dockField.press("ArrowUp");
  await expect(dockField).toHaveValue("Then run the whole suite\nand report back.");
  await dockField.press("ArrowUp");
  await expect(dockField).toHaveValue("Then run the whole suite\nand report back.");
  await dockField.press("ArrowUp");
  await expect(dockField).toHaveValue("Fix the failing login tests on atlas.");
  await dockField.press("ArrowDown");
  await expect(dockField).toHaveValue("Then run the whole suite\nand report back.");
  await dockField.press("ArrowDown");
  await expect(dockField).toHaveValue("Draft for later");
  await dockField.press("ArrowDown");
  await expect(dockField).toHaveValue("");
  await dockField.fill("half typed");
  await dockField.press("ArrowUp");
  await expect(dockField).toHaveValue("Draft for later");
  await dockField.press("ArrowDown");
  await expect(dockField).toHaveValue("half typed");
  await expect(pipField).toHaveValue("");
  await pipField.press("ArrowUp");
  await expect(pipField).toHaveValue("Fix the failing login tests.");
  await pipField.press("ArrowDown");
  await expect(pipField).toHaveValue("");
  assert.equal(fixture.requests.length, sentBeforeRecall, "recalling a message sends nothing");
  await dockField.fill("");
  await dockField.press("ArrowUp");
  await dockField.press("ArrowUp");
  await expect(dockField).toHaveValue("Then run the whole suite\nand report back.");
  await page.mouse.move(0, 0);
  await review("history-recall");
  await dockField.fill("");

  const ceoTurn = ceoChat.turns.at(-1);
  assert.equal(ceoTurn.state, "running");
  await pipTile.getByRole("button", { name: "New tile", exact: true }).click();
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("help");
  await launcher.getByRole("button", { name: /^Help/ }).click();
  await page.getByRole("region", { name: "Help", exact: true }).getByRole("button", { name: /^Start tour/ }).click();
  const tour = page.getByRole("dialog", { name: "Tour", exact: true });
  await tour.waitFor();
  await expect(tour.getByRole("button", { name: "Next" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(tour).toHaveCount(0);
  assert.equal(posts("/cancel").length, 0, "Escape leaves the tour before it stops anything");
  await dockField.focus();
  await page.keyboard.press("Escape");
  await ceo.getByText("Stopped", { exact: true }).waitFor();
  assert.equal(posts(`/chats/ceo-chat/turns/${ceoTurn.id}/cancel`).length, 1);
  await page.keyboard.press("Escape");
  assert.equal(posts("/cancel").length, 1, "Escape with nothing running stops nothing");

  const sendNow = pipTile.getByRole("button", { name: "Send now", exact: true });
  await pipField.fill("Also cover the expired case");
  await sendNow.waitFor();
  await expect(pipField).toHaveAttribute("aria-keyshortcuts", "Control+Enter Meta+Enter");
  await pipField.press("Control+Enter");
  await expect(pipField).toHaveValue("");
  const [steered] = posts("/chats/pip-chat/turns/pip-turn/steer").map((request) => request.body);
  assert.equal(steered.text, "Also cover the expired case");
  assert.equal(posts("/chats/pip-chat/queue").length, 0, "send now never takes the queue");
  await pipTile.getByText("Sent now, not taken yet", { exact: true }).waitFor();
  pipChat.live_steering.operations[0].state = "accepted";
  pipChat.live_steering.available = true;
  await pipTile.getByText("Taken into the turn", { exact: true }).waitFor();
  await pipField.fill("And the refresh race");
  await sendNow.waitFor();
  await pipField.fill("");
  await expect(pipField, "an agent that takes a message now is not said to make one wait").toHaveAttribute("placeholder", "Message Builder");
  await pipField.fill("And the refresh race");
  await page.mouse.move(0, 0);
  await review("send-now");
  await reviewPhonePane("send-now");
  await pipField.press("Enter");
  await pipTile.getByRole("button", { name: /^Queued/ }).waitFor();
  assert.deepEqual(posts("/chats/pip-chat/queue").map((request) => request.body.text), ["And the refresh race"], "Enter still queues");
  pipChat.live_steering.available = false;
  await pipField.fill("Then stop");
  await expect(sendNow).toHaveCount(0);
  await expect(pipTile.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await pipField.press("Control+Enter");
  await expect(pipField).toHaveValue("");
  assert.equal(posts("/chats/pip-chat/queue").length, 2);
  assert.equal(posts("/steer").length, 1, "without live steering the key sends through the queue");

  const line = (tile, text) => tile.getByText(text, { exact: true });
  const waits = (field, message) => expect(field, message).toHaveAttribute("placeholder", "Waits for this turn");
  await waits(pipField, "a turn not taking a message right now makes the next one wait");
  await expect(pipTile.getByText(/messages? queued/), "the queued rows list the waiting messages, so the composer does not count them").toHaveCount(0);
  const steering = pipChat.live_steering;
  delete pipChat.live_steering;
  await waits(pipField, "an agent that takes no message during a turn makes the next one wait");
  await pipField.fill("Check the logout path too");
  await expect(sendNow, "an agent that advertises no input during a turn is never offered send now").toHaveCount(0);
  await expect(pipTile.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await page.mouse.move(0, 0);
  await review("send-now-not-offered");
  await reviewPhonePane("send-now-not-offered");
  await pipField.fill("");
  pipChat.live_steering = steering;

  const [raceMessage, stopMessage] = pipChat.message_queue;
  const queuedRow = (tile, text) => tile.getByRole("button", { name: new RegExp(`^Queued\\s*${text}`) });
  const editor = (tile) => tile.getByRole("textbox", { name: "Queued message", exact: true });
  await queuedRow(pipTile, "And the refresh race").click();
  await pipTile.getByRole("button", { name: "Edit", exact: true }).click();
  await expect(editor(pipTile)).toHaveValue("And the refresh race");
  await editor(pipTile).fill("And the refresh race, after a reload");
  await page.mouse.move(0, 0);
  await review("queued-edit");
  await reviewPhonePane("queued-edit");
  await page.reload();
  await expect(editor(pipTile), "an open edit survives a reload").toHaveValue("And the refresh race, after a reload");
  await pipTile.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor(pipTile)).toHaveCount(0);
  assert.deepEqual(posts(`/chats/pip-chat/queue/${raceMessage.id}`).map((request) => request.body), [{ action: "edit", expected_revision: 1, text: "And the refresh race, after a reload" }]);
  await queuedRow(pipTile, "And the refresh race, after a reload").waitFor();
  await expect(pipTile.getByRole("button", { name: "Edit", exact: true }), "a saved edit closes its row").toHaveCount(0);

  const other = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
  other.on("pageerror", (error) => errors.push(`other: ${error.message}`));
  other.on("console", (message) => {
    if (message.type() === "error" && !isUnservedRoute(message.location().url) && !fixture.failedOnPurpose.has(message.location().url)) errors.push(`other: ${message.text()}`);
  });
  await fixture.install(other);
  await other.goto(origin);
  await other.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Login tests/ }).click();
  const otherTile = other.getByRole("region", { name: "Login tests", exact: true });
  const enqueued = () => posts("/chats/pip-chat/queue").length;
  const enqueuedBeforeConflict = enqueued();
  await queuedRow(pipTile, "Then stop").click();
  await pipTile.getByRole("button", { name: "Edit", exact: true }).click();
  await editor(pipTile).fill("Then stop, from the desk");
  await queuedRow(otherTile, "Then stop").click();
  await otherTile.getByRole("button", { name: "Edit", exact: true }).click();
  await editor(otherTile).fill("Then stop, from the other screen");
  await otherTile.getByRole("button", { name: "Save", exact: true }).click();
  await expect.poll(() => stopMessage.text).toBe("Then stop, from the other screen");
  await queuedRow(pipTile, "Then stop, from the other screen").waitFor();
  await expect(editor(pipTile), "a change on another screen leaves an open edit alone").toHaveValue("Then stop, from the desk");
  await pipTile.getByRole("button", { name: "Save", exact: true }).click();
  await line(pipTile, "Not saved because the message changed on another screen; your words are in the field below").waitFor();
  await expect(pipField).toHaveValue("Then stop, from the desk");
  assert.equal(stopMessage.text, "Then stop, from the other screen", "the other screen's words stand");
  assert.equal(stopMessage.revision, 2);
  assert.equal(enqueued(), enqueuedBeforeConflict, "a conflict sends nothing by itself");
  await page.mouse.move(0, 0);
  await review("queued-conflict");
  await reviewPhonePane("queued-conflict");
  await page.reload();
  await expect(pipField, "the kept words survive a reload").toHaveValue("Then stop, from the desk");
  await pipField.fill("");
  await queuedRow(pipTile, "Then stop, from the other screen").click();
  await pipTile.getByRole("button", { name: "Edit", exact: true }).click();
  await editor(pipTile).fill("Stop once the suite is green");
  await otherTile.getByRole("button", { name: "Cancel", exact: true }).click();
  await line(pipTile, "The message left the queue on another screen; your edit is in the field below").waitFor();
  await expect(pipField).toHaveValue("Stop once the suite is green");
  await expect(editor(pipTile)).toHaveCount(0);
  assert.equal(enqueued(), enqueuedBeforeConflict, "an edit whose message left the queue sends nothing by itself");
  await waits(pipField, "the field still says a message waits while one stays queued");
  await other.close();
  await pipField.fill("");
  await page.mouse.move(0, 0);
  await review("queued-line");
  await reviewPhonePane("queued-line");

  fileReads.length = 0;
  await pipField.fill("Look at @ma");
  await expect(files.getByRole("option")).toHaveText([/^main\.rs\s*src$/]);
  await expect(pipField).toHaveAttribute("aria-expanded", "true");
  await pipField.press("Enter");
  await expect(pipField).toHaveValue("Look at @src/main.rs ");
  await expect(files).toHaveCount(0);
  await pipField.pressSequentially("and @");
  await expect(files.getByRole("option")).toHaveCount(4);
  await page.mouse.move(0, 0);
  await review("mention-menu");
  await pipField.press("Control+End");
  await expect(files.getByRole("option")).toHaveCount(4);
  await pipField.press("ArrowDown");
  await expect(files.getByRole("option", { selected: true })).toContainText("diagram.png");
  await pipField.press("Tab");
  await expect(pipField).toHaveValue("Look at @src/main.rs and @diagram.png ");
  await pipField.pressSequentially("@zzz");
  await pipTile.getByText("No matching files", { exact: true }).waitFor();
  await pipField.press("Escape");
  await expect(pipTile.locator("[data-feature='mention-menu']")).toHaveCount(0);
  assert.equal(posts("/cancel").length, 1, "Escape on the file list stops nothing");
  assert.equal(posts("/chats/pip-chat/queue").length, 2, "choosing a file sends nothing");
  assert.ok(fileReads.every((address) => new URL(address).pathname === "/v2/projects/atlas/files"), "files come from the conversation's project");

  fixture.isServingFiles = false;
  await pipField.fill("");
  await pipField.fill("@");
  await pipTile.getByText("Files are not reported yet", { exact: true }).waitFor();
  await page.mouse.move(0, 0);
  await review("mention-unserved");
  await pipField.fill("");

  const starts = () => posts("/v2/sessions");
  const messagesBeforeShell = posts("/queue").length + posts("/steer").length;
  const run = pipTile.getByRole("button", { name: "Run", exact: true });
  pipChat.live_steering.available = true;
  await pipField.fill("Then check the logs");
  await sendNow.waitFor();
  await pipField.fill("");
  await pipField.press("!");
  await expect(run, "the mark alone has nothing to run").toBeDisabled();
  await expect(sendNow).toHaveCount(0);
  await pipField.press("Enter");
  await pipField.pressSequentially(" cargo test login");
  await expect(run).toBeEnabled();
  await expect(pipTile.getByRole("button", { name: "Send", exact: true })).toHaveCount(0);
  await page.mouse.move(0, 0);
  await review("shell-mode");
  fixture.sessionStartRefusal = "no job slot is free";
  await pipField.press("Enter");
  await pipTile.getByText("no job slot is free", { exact: true }).waitFor();
  await expect(pipField, "a command the engine refused stays in the field").toHaveValue("! cargo test login");
  const [refused] = starts().map((request) => request.body);
  fixture.sessionStartRefusal = null;
  await pipField.press("Control+Enter");
  const terminal = page.getByRole("region", { name: "Terminal", exact: true });
  await terminal.getByText("Starting", { exact: true }).waitFor();
  await expect(pipField).toHaveValue("");
  await expect(pipTile.getByText("no job slot is free", { exact: true })).toHaveCount(0);
  assert.equal(starts().length, 2);
  const started = starts().at(-1).body;
  assert.deepEqual(Object.keys(started).sort(), ["argv", "cwd", "id"], "a command sends only what the engine's session start accepts");
  assert.match(started.id, /^terminal-[0-9a-f-]{36}$/);
  assert.equal(started.id, refused.id, "the same command sent again keeps its ID, so the engine can refuse a repeat");
  assert.equal(started.cwd, pipChat.cwd);
  assert.deepEqual(started.argv, ["bash", "-lc", "cargo test login"]);
  assert.equal(posts("/queue").length + posts("/steer").length, messagesBeforeShell, "a command never reaches the goblin");
  await terminal.getByRole("button", { name: "Close tile", exact: true }).click();
  await pipTile.getByRole("group", { name: "Next step", exact: true }).getByRole("button", { name: "!rm -rf build", exact: true }).click();
  await expect(pipField).toHaveValue(/!rm -rf build$/);
  await expect(pipTile.getByRole("button", { name: "Send now", exact: true }), "words a goblin offered are a message, never a command").toBeVisible();
  await expect(run).toHaveCount(0);
  await pipField.fill("");
  await dockField.pressSequentially("!git status");
  await expect(ceo.getByRole("button", { name: "Run", exact: true })).toBeEnabled();
  await dockField.press("Enter");
  await terminal.getByText("Starting", { exact: true }).waitFor();
  assert.deepEqual(starts().at(-1).body.argv, ["bash", "-lc", "git status"]);
  assert.equal(starts().at(-1).body.cwd, ceoChat.cwd);
  await expect(dockField).toHaveValue("");
  await terminal.getByRole("button", { name: "Close tile", exact: true }).click();
  pipChat.live_steering.available = false;

  fixture.sessionStartRefusal = "no job slot is free";
  await pipField.pressSequentially("!date");
  await pipField.press("Enter");
  await pipTile.getByText("no job slot is free", { exact: true }).waitFor();
  await pipTile.getByRole("button", { name: "Close tile", exact: true }).click();
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  await pipField.press("Enter");
  await expect.poll(() => starts().filter((request) => request.body.argv.at(-1) === "date").length).toBe(2);
  const [first, again] = starts().filter((request) => request.body.argv.at(-1) === "date").map((request) => request.body.id);
  assert.equal(again, first, "a command whose tile was closed and reopened keeps its ID");
  fixture.sessionStartRefusal = null;
  await pipField.fill("");

  const dockRun = ceo.getByRole("button", { name: "Run", exact: true });
  const dockSend = ceo.getByRole("button", { name: "Send", exact: true });
  const isNeverRun = async (words, what) => {
    await expect(dockField, what).toHaveValue(words);
    await expect(dockSend, what).toBeEnabled();
    await expect(dockRun, what).toHaveCount(0);
  };
  const pasteIntoDock = async (words) => {
    await page.evaluate((text) => navigator.clipboard.writeText(text), words);
    await dockField.press("Control+V");
  };
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  const startsBeforeStrangers = starts().length;
  await pasteIntoDock("!rm -rf build");
  await isNeverRun("!rm -rf build", "a command pasted whole is a message");
  await dockField.fill("");
  await pasteIntoDock("!");
  await pasteIntoDock("rm -rf build");
  await isNeverRun("!rm -rf build", "a pasted mark opens nothing");
  await dockField.fill("");
  await page.evaluate(() => {
    const source = document.body.appendChild(document.createElement("div"));
    source.textContent = "drag me";
    source.draggable = true;
    source.id = "stranger";
    source.style.cssText = "position:fixed;top:0;left:0;z-index:99";
    source.addEventListener("dragstart", (event) => event.dataTransfer.setData("text/plain", "!rm -rf build"));
  });
  await page.locator("#stranger").dragTo(dockField);
  await page.evaluate(() => document.getElementById("stranger").remove());
  await isNeverRun("!rm -rf build", "dropped words are a message");
  await dockField.fill("");
  ceoChat.turns.push(ownerTurn("ceo-recalled", "!rm -rf build"));
  await page.reload();
  await expect(dockField).toHaveValue("");
  await dockField.press("ArrowUp");
  await isNeverRun("!rm -rf build", "a recalled message is a message");
  await dockField.fill("");
  await dockField.pressSequentially("!git log");
  await expect(dockRun).toBeEnabled();
  const saved = await page.evaluate(() => new Promise((resolve, reject) => {
    const deadline = AbortSignal.timeout(6000);
    deadline.addEventListener("abort", () => reject(deadline.reason), { once: true });
    window.dispatchEvent(new CustomEvent("goblins-save", { detail: resolve }));
  }));
  assert.equal(saved, true, "Restart UI waits for the final keystroke");
  assert.deepEqual(fixture.keptEntries("draft.").find(([chat]) => chat === ceoChat.id), [ceoChat.id, "!git log"]);
  await page.reload();
  await isNeverRun("!git log", "a restored draft is a message");
  await dockField.fill("");
  await dockField.press("!");
  await pasteIntoDock("ls -la");
  await expect(dockRun, "the owner pastes into a command they opened").toBeEnabled();
  await dockField.press("Control+A");
  await pasteIntoDock("!rm -rf build");
  await isNeverRun("!rm -rf build", "a paste over the typed mark closes the command");
  await dockField.fill("");
  await dockField.press("!");
  await pasteIntoDock("echo " + "a".repeat(LONG_PASTE_BYTES));
  await expect(dockField, "a long paste into a command stays in the command").toHaveValue("!echo " + "a".repeat(LONG_PASTE_BYTES));
  await dockField.fill("");
  await dockField.pressSequentially("!cat @");
  await expect(dockRun).toBeEnabled();
  await expect(ceo.locator("[data-feature='mention-menu']"), "a file name is never put into a command").toHaveCount(0);
  await dockField.press("ArrowUp");
  await expect(dockField, "recall leaves a command alone").toHaveValue("!cat @");
  await dockField.fill("");
  assert.equal(starts().length, startsBeforeStrangers);

  const PICTURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  const LONG_PASTE = "one row of the log\n".repeat(500);
  assert.ok(Buffer.byteLength(LONG_PASTE) > LONG_PASTE_BYTES);
  const attach = pipTile.getByRole("button", { name: "Attach", exact: true });
  const attached = pipTile.getByRole("list", { name: "Attachments", exact: true }).getByRole("listitem");
  const storedAttachments = async () => fixture.keptEntries("files.");
  const choose = async (files) => {
    const choosing = page.waitForEvent("filechooser");
    await attach.click();
    const chooser = await choosing;
    assert.ok(chooser.isMultiple(), "the picker takes several files at once");
    await chooser.setFiles(files);
  };
  const paste = (clip) =>
    pipField.evaluate(
      (field, { text, files }) => {
        const data = new DataTransfer();
        if (text) data.setData("text/plain", text);
        for (const file of files) data.items.add(new File([Uint8Array.from(file.bytes)], file.name, { type: file.type }));
        return field.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
      },
      { text: "", files: [], ...clip },
    );
  const queuedBefore = posts("/chats/pip-chat/queue");
  assert.ok(queuedBefore.every((request) => !("attachments" in request.body)), "a message with nothing attached names no attachments");
  await choose([
    { name: "notes.md", mimeType: "text/markdown", buffer: Buffer.from("# Notes\n") },
    { name: "diagram.png", mimeType: "image/png", buffer: Buffer.from(PICTURE) },
  ]);
  await expect(attached).toHaveText([/^notes\.md\s*8 B$/, /^diagram\.png\s*8 B$/]);
  assert.equal(await paste({ files: [{ name: "shot.png", type: "image/png", bytes: [...PICTURE, 1] }] }), false, "a pasted picture is attached, not typed");
  await expect(attached).toHaveCount(3);
  assert.equal(await paste({ text: "a short line" }), true, "a short paste is left to the field");
  assert.equal(await paste({ text: LONG_PASTE }), false, "a long paste is kept as a file");
  await expect(attached.last()).toHaveText(/^pasted\.txt\s*10 KB$/);
  await expect(pipField, "the words of a long paste stay out of the field").toHaveValue("");
  assert.equal(fixture.attachmentUploads.at(-1).text, LONG_PASTE, "the file holds exactly what was pasted");
  const dropped = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.items.add(new File(["a,b\n1,2\n"], "caf\u00e9 table.csv", { type: "text/csv" }));
    return data;
  });
  await pipField.dispatchEvent("dragover", { dataTransfer: dropped });
  await pipField.dispatchEvent("drop", { dataTransfer: dropped });
  await expect(attached).toHaveCount(5);
  assert.deepEqual(fixture.attachmentUploads.map((upload) => upload.name), ["notes.md", "diagram.png", "shot.png", "pasted.txt", "caf\u00e9 table.csv"]);
  assert.ok(fixture.attachmentUploads.every((upload) => upload.chat === "pip-chat"), "a file goes to the conversation it was added in");
  assert.equal(new Set(fixture.attachmentUploads.map((upload) => upload.operation)).size, 5, "each file is one upload with its own operation ID");
  await pipTile.getByRole("button", { name: "Remove shot.png", exact: true }).click();
  await expect(attached).toHaveText([/^notes\.md/, /^diagram\.png/, /^pasted\.txt/, /^caf\u00e9 table\.csv/]);
  await expect(ceo.getByRole("list", { name: "Attachments", exact: true })).toHaveCount(0);
  const uploadsBeforeRefusals = fixture.attachmentUploads.length;
  const tooLarge = await page.evaluateHandle(() => {
    const data = new DataTransfer();
    data.items.add(new File([new Uint8Array(20 * 1024 * 1024 + 1)], "disk.img"));
    return data;
  });
  await pipField.dispatchEvent("drop", { dataTransfer: tooLarge });
  await pipTile.getByRole("alert").getByText("Not added: a file is at most 20 MiB", { exact: true }).waitFor();
  const dropFolder = (tree, moved = {}) =>
    pipField.evaluate(
      (field, { tree, moved }) => {
        const entryOf = (fullPath, content) => {
          const name = fullPath.split("/").at(-1);
          const path = moved[fullPath] ?? fullPath;
          if (content === null) return { isFile: false, isDirectory: false, name, fullPath: path };
          if (typeof content === "string") return { isFile: true, isDirectory: false, name, fullPath: path, file: (found) => found(new File([content], name)) };
          const children = Object.entries(content).map(([child, inner]) => entryOf(`${fullPath}/${child}`, inner));
          return {
            isFile: false,
            isDirectory: true,
            name,
            fullPath: path,
            createReader: () => {
              let isRead = false;
              return { readEntries: (found) => found(isRead ? [] : ((isRead = true), children)) };
            },
          };
        };
        const data = new DataTransfer();
        data.items.add(new File([], "src"));
        const entry = DataTransferItem.prototype.webkitGetAsEntry;
        DataTransferItem.prototype.webkitGetAsEntry = () => entryOf("/src", tree);
        field.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
        DataTransferItem.prototype.webkitGetAsEntry = entry;
      },
      { tree, moved },
    );
  await dropFolder({ "a.rs": "a", "b.rs": "b", "c.rs": "c", "d.rs": "d", "e.rs": "e" });
  await pipTile.getByRole("alert").getByText("Not added: only 4 more files fit, and the folder holds more", { exact: true }).waitFor();
  await dropFolder({ "main.rs": "fn main() {}" }, { "/src/main.rs": "/src/../outside.txt" });
  await pipTile.getByRole("alert").getByText("Not added: a folder's files must stay inside it", { exact: true }).waitFor();
  await dropFolder({ "main.rs": "fn main() {}", current: null });
  await pipTile.getByRole("alert").getByText("Not added: the folder holds a link or something else that is not a file", { exact: true }).waitFor();
  await expect(attached).toHaveCount(4);
  assert.equal(fixture.attachmentUploads.length, uploadsBeforeRefusals, "a refused file or folder is never uploaded");
  await dropFolder({ "main.rs": "fn main() {}", lib: { "login.rs": "pub fn login() {}" } });
  await expect(attached).toHaveCount(6);
  await expect(attached.nth(4)).toHaveText(/^src\/main\.rs\s*12 B$/);
  await expect(attached.nth(5)).toHaveText(/^src\/lib\/login\.rs\s*17 B$/);
  await expect(pipTile.getByRole("alert")).toHaveCount(0);
  const byName = (left, right) => left[0].localeCompare(right[0]);
  assert.deepEqual(fixture.attachmentUploads.slice(-2).map((upload) => [upload.name, upload.text, upload.chat]).sort(byName), [["src/lib/login.rs", "pub fn login() {}", "pip-chat"], ["src/main.rs", "fn main() {}", "pip-chat"]], "a folder arrives as its files, each named by its path inside it");
  await page.mouse.move(0, 0);
  await review("folder-dropped");
  await reviewPhonePane("folder-dropped");
  await pipTile.getByRole("button", { name: "Remove src/main.rs", exact: true }).click();
  await pipTile.getByRole("button", { name: "Remove src/lib/login.rs", exact: true }).click();
  await expect(attached).toHaveCount(4);
  pipChat.live_steering.available = true;
  await pipField.fill("Read these before the next run");
  await expect(pipTile.getByRole("button", { name: "Send", exact: true }), "a message with files takes the queue, which carries them").toBeEnabled();
  await expect(sendNow).toHaveCount(0);
  await page.mouse.move(0, 0);
  await review("attachments");
  await page.reload();
  await expect(attached, "files the engine holds survive a reload with the draft").toHaveText([/^notes\.md/, /^diagram\.png/, /^pasted\.txt/, /^caf\u00e9 table\.csv/]);
  await expect(pipField).toHaveValue("Read these before the next run");
  await pipField.press("Control+Enter");
  await expect(attached).toHaveCount(0);
  await expect(pipField).toHaveValue("");
  const withFiles = posts("/chats/pip-chat/queue").at(-1).body;
  assert.equal(withFiles.text, "Read these before the next run");
  assert.deepEqual(withFiles.attachments, ["notes.md", "diagram.png", "pasted.txt", "caf\u00e9 table.csv"].map((name) => fixture.attachmentUploads.find((upload) => upload.name === name).id));
  assert.equal(posts("/steer").length, 1, "files never go through send now");
  await expect.poll(storedAttachments, { message: "sent files leave the engine" }).toEqual([]);
  pipChat.live_steering.available = false;

  fixture.queueRefusal = "the message names a file that is not an upload of this conversation's project; attach it again";
  await choose([{ name: "notes.md", mimeType: "text/markdown", buffer: Buffer.from("# Notes\n") }]);
  await expect(attached).toHaveText([/^notes\.md\s*8 B$/]);
  await pipField.fill("Read this one");
  await pipField.press("Enter");
  await pipTile.getByText(fixture.queueRefusal, { exact: true }).waitFor();
  await expect(attached, "a message the queue refuses keeps its files").toHaveText([/^notes\.md/]);
  await expect(pipField, "and its words").toHaveValue("Read this one");
  const refusedMessage = posts("/chats/pip-chat/queue").at(-1).body;
  fixture.queueRefusal = null;
  await pipField.press("Enter");
  await expect(attached).toHaveCount(0);
  await expect(pipField).toHaveValue("");
  const repeatedMessage = posts("/chats/pip-chat/queue").at(-1).body;
  assert.equal(repeatedMessage.id, refusedMessage.id, "the same message sent again keeps its operation ID");
  assert.deepEqual(repeatedMessage.attachments, refusedMessage.attachments);

  await choose(Array.from({ length: MAX_ATTACHMENTS + 1 }, (_, index) => ({ name: `page-${index + 1}.txt`, mimeType: "text/plain", buffer: Buffer.from(`page ${index + 1}`) })));
  await expect(attached).toHaveCount(MAX_ATTACHMENTS);
  await pipTile.getByText("8 files at most", { exact: true }).waitFor();
  await expect(attached.last()).toHaveText(/^page-8\.txt/);
  for (let index = 1; index <= MAX_ATTACHMENTS; index++) await pipTile.getByRole("button", { name: `Remove page-${index}.txt`, exact: true }).click();
  await expect(attached).toHaveCount(0);
  await expect.poll(storedAttachments).toEqual([]);

  fixture.chatsTakingNoPictures.add("pip-chat");
  await choose([{ name: "screen.png", mimeType: "image/png", buffer: Buffer.from([...PICTURE, 2]) }]);
  await pipTile.getByText("Not added: this agent does not take pictures", { exact: true }).waitFor();
  await expect(attached).toHaveCount(0);
  const refusePicture = async (label) => {
    if (label === "phone") return;
    const pane = label === "pane" ? page : pipTile;
    const choosing = page.waitForEvent("filechooser");
    await pane.getByRole("button", { name: "Attach", exact: true }).click();
    await (await choosing).setFiles([{ name: "screen.png", mimeType: "image/png", buffer: Buffer.from([...PICTURE, 2]) }]);
    await pane.getByText("Not added: this agent does not take pictures", { exact: true }).waitFor();
    await page.mouse.move(0, 0);
  };
  await page.mouse.move(0, 0);
  await review("picture-refused", refusePicture);
  await reviewPhonePane("picture-refused", refusePicture);
  fixture.chatsTakingNoPictures.delete("pip-chat");

  fixture.attachmentRefusal = "the file is larger than 20 MiB";
  await choose([{ name: "video.mov", mimeType: "video/quicktime", buffer: Buffer.from([0, 1, 2]) }]);
  await pipTile.getByText("Not added: the file is larger than 20 MiB", { exact: true }).waitFor();
  await expect(attached).toHaveCount(0);
  fixture.attachmentRefusal = null;
  const uploadsSent = fixture.attachmentUploads.length;
  assert.equal(await paste({ files: [{ name: "line\nbreak.md", type: "text/markdown", bytes: [35] }] }), false);
  await pipTile.getByText("Not added: a file name cannot hold a control character", { exact: true }).waitFor();
  await expect(attached).toHaveCount(0);
  assert.equal(fixture.attachmentUploads.length, uploadsSent, "a name a header cannot carry is never sent");
  fixture.isServingAttachments = false;
  await pipField.fill("Before the log: ");
  assert.equal(await paste({ text: LONG_PASTE }), false);
  await pipTile.getByText("Attachments are not reported yet", { exact: true }).waitFor();
  await expect(pipField, "a paste the engine cannot keep as a file stays as words").toHaveValue(`Before the log: ${LONG_PASTE}`);
  await expect(attached).toHaveCount(0);
  await expect(attach, "attach is off once the engine has said it keeps no files").toBeDisabled();
  await expect(ceo.getByRole("button", { name: "Attach", exact: true })).toBeDisabled();
  const uploadsTried = fixture.failedOnPurpose.size;
  assert.equal(await paste({ text: LONG_PASTE }), true, "a later long paste is left to the field");
  assert.equal(fixture.failedOnPurpose.size, uploadsTried, "nothing is sent to a route the engine does not have");
  await page.mouse.move(0, 0);
  await review("attachments-unserved");
  fixture.isServingAttachments = true;
  await pipField.fill("");

  assert.equal(pipTurn.state, "running");
  await pipField.fill("keep these words");
  await pipField.press("Control+a");
  await pipField.press("Control+c");
  await pipField.press("End");
  await pipField.press("Control+Shift+c");
  assert.equal(posts("/cancel").length, 1, "copying selected words stops nothing, and neither does another chord on the same letter");
  await pipField.press("Control+c");
  await pipTile.getByText("Stopped", { exact: true }).waitFor();
  assert.equal(posts("/chats/pip-chat/turns/pip-turn/cancel").length, 1, "Ctrl C with nothing selected stops the running turn");
  await expect(pipField, "the interrupt key leaves the draft alone").toHaveValue("keep these words");
  await pipField.press("Control+c");
  assert.equal(posts("/cancel").length, 2, "with nothing running the interrupt key stops nothing");
  await pipField.fill("");

  fixture.isServingFiles = true;
  pipChat.name = "Pip";
  const goblins = page.getByRole("listbox", { name: "Goblins", exact: true });
  await expect(crew.getByRole("button", { name: /^Login tests/ })).toContainText("Pip");
  await dockField.fill("Ask @");
  await expect(goblins.getByRole("option")).toHaveText([/^Pip\s*Login tests$/]);
  await expect(goblins.getByRole("option").locator("img")).toHaveCount(1);
  await expect(files.getByRole("option")).toHaveCount(4);
  const [goblinList, fileList] = [await goblins.boundingBox(), await files.boundingBox()];
  assert.ok(goblinList.y + goblinList.height <= fileList.y, "the goblins sit above the files");
  await expect(dockField).toHaveAttribute("aria-controls", /^\S+ \S+$/);
  await expect(goblins.getByRole("option", { selected: true })).toContainText("Pip");
  await page.mouse.move(0, 0);
  await review("goblin-mentions");
  await dockField.press("Control+End");
  await expect(goblins.getByRole("option")).toHaveCount(1);
  await dockField.press("ArrowDown");
  await expect(files.getByRole("option", { selected: true })).toHaveCount(1);
  await expect(goblins.getByRole("option", { selected: true })).toHaveCount(0);
  await dockField.press("ArrowUp");
  await dockField.press("Enter");
  await expect(dockField).toHaveValue("Ask @Pip ");
  await expect(page.locator("[data-feature='mention-menu']")).toHaveCount(0);
  await dockField.pressSequentially("to rerun @lo");
  await expect(goblins.getByRole("option")).toHaveText([/^Pip\s*Login tests$/]);
  await dockField.press("Backspace");
  await dockField.press("Backspace");
  await dockField.pressSequentially("zzz");
  await ceo.getByText("No matching files", { exact: true }).waitFor();
  await expect(goblins).toHaveCount(0);
  await dockField.fill("Ask @Pip to rerun the suite");
  await dockField.press("Enter");
  await ceo.getByText("Ask @Pip to rerun the suite").first().waitFor();
  assert.equal(posts("/chats/ceo-chat/queue").at(-1).body.text, "Ask @Pip to rerun the suite", "a goblin mention reaches the CEO as the goblin's name in the text");

  assert.deepEqual(errors, []);
  console.log("Composer browser check passed against the fixture controller: drafts across a reload, Up and Down recall, Escape after the tour, the interrupt key, a command run in a terminal, files attached by the picker, a paste and a drop, a long paste kept as a file, a folder dropped as its files, a picture refused for an agent that takes none, send now through live steering and the line that says when a message queues instead, a queued message edited and an edit that met another screen's change kept in the field without sending, and file and goblin mentions, in both themes at desktop and phone width.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "composer-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
