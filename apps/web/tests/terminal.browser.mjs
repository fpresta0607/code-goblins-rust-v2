import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const TERMINAL_ID = /^terminal-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

const fixture = createFixtureController();
const { requests, frames, sessions, chats } = fixture;
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const ceoTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [ceoTurn], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(ceoTurn.id, [{ seq: 1, turn_id: ceoTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error") return;
  if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
  errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="terminal"]');
const screen = page.locator('[data-feature="terminal-screen"]');
const terminalInput = page.getByRole("textbox", { name: "Terminal input", exact: true });
const starts = () => requests.filter((request) => request.path === "/v2/sessions");
const tickets = () => requests.filter((request) => request.path.endsWith("/terminal/ticket"));
const sent = (type) => frames.filter((frame) => frame.type === type);
const typed = () => sent("input").map((frame) => frame.data).join("");
const attachments = () => sent("attached").length;
const lastSocket = () => fixture.sockets.at(-1).ws;
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

const review = async (name, shown, widths = ["desktop", "phone"]) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]].filter(([width]) => widths.includes(width))) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await shown.waitFor();
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${label}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${name} ${theme} ${label}: every control is on screen`);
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

const openTerminalTool = async () => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Terminal", exact: true }).click();
  await tile.waitFor();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await openTerminalTool();
  const started = tile.getByRole("group", { name: "Start in", exact: true });
  await tile.getByRole("heading", { name: "Terminals open here", exact: true }).waitFor();
  await expect(started, "with no terminal yet the tile is one line and one button").toHaveCount(0);
  await review("terminal-empty", tile.getByRole("heading", { name: "Terminals open here", exact: true }));
  await tile.getByRole("button", { name: "Open terminal", exact: true }).click();
  await started.getByRole("button", { name: "Atlas /projects/atlas", exact: true }).waitFor();
  await started.getByRole("button", { name: "Studio /projects/studio", exact: true }).waitFor();
  await tile.getByRole("button", { name: "Back", exact: true }).click();
  await tile.getByRole("button", { name: "Open terminal", exact: true }).press("Enter");
  assert.equal(starts().length, 0, "opening the terminal tool starts no shell");
  assert.equal(attachments(), 0, "opening the terminal tool attaches to nothing");
  await review("terminal-chooser", started, ["desktop"]);

  await started.getByRole("button", { name: "Atlas /projects/atlas", exact: true }).click();
  await tile.getByText("Starting", { exact: true }).waitFor();
  assert.equal(starts().length, 1, "one press starts one shell");
  const [start] = starts();
  assert.deepEqual(Object.keys(start.body).sort(), ["argv", "cwd", "id"]);
  assert.match(start.body.id, TERMINAL_ID);
  assert.equal(start.body.cwd, "/projects/atlas");
  assert.deepEqual(start.body.argv, ["bash"]);
  await expect(tile.getByText("Atlas", { exact: true })).toBeVisible();

  const shell = sessions.find((session) => session.id === start.body.id);
  shell.launch_state = "running";
  shell.address = "terminal-owner-shell";
  await expect(screen.getByText("$ cargo check")).toBeVisible();
  await expect(tile.getByRole("status")).toHaveCount(0);
  assert.equal(tickets().length, 1);
  assert.equal(tickets()[0].body.observe, false);
  assert.ok(tickets()[0].body.cols >= 2 && tickets()[0].body.rows >= 1);
  const [attached] = sent("attached");
  assert.equal(new URL(attached.url).search, "", "the socket address carries no ticket or token");
  assert.ok(!attached.url.includes("fixture-ticket") && !attached.url.includes("browser-test-token"));
  await expect(terminalInput).toBeFocused();

  await page.keyboard.type("pwd");
  await page.keyboard.press("Enter");
  await expect.poll(typed, { message: "each key reaches the shell" }).toBe("pwd\r");
  await terminalInput.evaluate((field, text) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    field.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, "echo pasted");
  await expect.poll(typed, { message: "a paste reaches the shell" }).toContain("echo pasted");
  const beforeHugePaste = sent("input").length;
  await terminalInput.evaluate((field, text) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    field.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, "x".repeat(70 * 1024));
  await tile.getByText("Paste too large", { exact: true }).waitFor();
  assert.equal(sent("input").length, beforeHugePaste, "a paste over the limit is held back, never cut");
  await page.keyboard.type("l");
  await expect(tile.getByText("Paste too large", { exact: true })).toHaveCount(0);
  assert.ok(sent("credit").some((frame) => frame.bytes > 0), "output is acknowledged as it is drawn");

  const resizesBefore = sent("resize").length;
  await page.setViewportSize({ width: 1100, height: 700 });
  await expect.poll(() => sent("resize").length, { message: "the terminal follows the tile's size" }).toBeGreaterThan(resizesBefore);
  const resize = sent("resize").at(-1);
  assert.ok(resize.cols >= 2 && resize.cols <= 1000 && resize.rows >= 1 && resize.rows <= 1000);
  await page.setViewportSize(DESKTOP);

  lastSocket().send(Buffer.from('<img src=x onerror="window.owned=1"><b>bold</b>\r\n'));
  await expect(screen.getByText('<img src=x onerror="window.owned=1"><b>bold</b>')).toBeVisible();
  assert.equal(await screen.locator("img, b").count(), 0, "output is drawn as text, never as markup");
  assert.equal(await page.evaluate(() => "owned" in window), false);

  lastSocket().send(Buffer.from(Array.from({ length: 120 }, (_, index) => `scroll line ${index + 1}`).join("\r\n") + "\r\n"));
  await expect(screen.getByText("scroll line 120", { exact: true })).toBeVisible();
  await expect(screen.getByText("scroll line 1", { exact: true })).toHaveCount(0);
  await screen.hover();
  for (let step = 0; step < 80; step++) await page.mouse.wheel(0, -1000);
  await expect(screen.getByText("scroll line 1", { exact: true }), "earlier output stays in the scrollback").toBeVisible();
  for (let step = 0; step < 80; step++) await page.mouse.wheel(0, 1000);
  await expect(screen.getByText("scroll line 120", { exact: true })).toBeVisible();
  await review("terminal-live", screen);

  const closesBefore = sent("close").length;
  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(tile).toHaveCount(0);
  await expect.poll(() => sent("close").length, { message: "closing the tile detaches the viewer" }).toBe(closesBefore + 1);
  assert.equal(requests.filter((request) => request.path.endsWith("/kill") || request.path.endsWith("/interrupt")).length, 0, "closing the tile never stops the terminal");
  assert.equal(shell.launch_state, "running");

  const attachedBefore = attachments();
  await openTerminalTool();
  await tile.getByRole("group", { name: "Terminals", exact: true }).getByRole("button", { name: "Atlas running", exact: true }).click();
  await expect.poll(attachments, { message: "opening it again attaches to the same terminal" }).toBe(attachedBefore + 1);
  assert.equal(tickets().at(-1).path, `/v2/sessions/${shell.id}/terminal/ticket`);
  assert.equal(starts().length, 1, "attaching again starts no second shell");
  await expect(screen.getByText("$ cargo check").first()).toBeVisible();

  fixture.isOffline = true;
  lastSocket().close();
  await tile.getByText("Engine offline", { exact: true }).waitFor();
  await expect(tile.getByRole("button", { name: "Reconnect", exact: true })).toHaveCount(0);
  await expect(screen.getByText("$ cargo check").first()).toBeVisible();
  await review("terminal-offline", tile.getByText("Engine offline", { exact: true }), ["desktop"]);
  const attachedWhileOffline = attachments();
  fixture.isOffline = false;
  await tile.getByText("Detached", { exact: true }).waitFor();
  assert.equal(attachments(), attachedWhileOffline, "a terminal is attached again only when the owner asks");
  await review("terminal-detached", tile.getByText("Detached", { exact: true }), ["desktop"]);
  await tile.getByRole("button", { name: "Reconnect", exact: true }).click();
  await expect.poll(attachments).toBe(attachedWhileOffline + 1);
  await expect(tile.getByText("Detached", { exact: true })).toHaveCount(0);
  await expect(screen.getByText("$ cargo check").first()).toBeVisible();

  lastSocket().send("not a notice");
  await tile.getByText("Unexpected terminal notice", { exact: true }).waitFor();
  const inputsAfterRefusal = sent("input").length;
  await terminalInput.focus();
  await page.keyboard.type("held");
  assert.equal(sent("input").length, inputsAfterRefusal, "after a notice it cannot read the screen takes no input");
  const attachedBeforeRetry = attachments();
  await tile.getByRole("button", { name: "Reconnect", exact: true }).click();
  await expect.poll(attachments).toBe(attachedBeforeRetry + 1);
  await expect(tile.getByText("Unexpected terminal notice", { exact: true })).toHaveCount(0);
  await expect(tile.getByRole("status")).toHaveCount(0);

  lastSocket().send(JSON.stringify({ type: "closed", reason: { reason: "exited" } }));
  shell.launch_state = "finished";
  await tile.getByText("Terminal ended", { exact: true }).waitFor();
  await expect(tile.getByRole("button", { name: "Reconnect", exact: true })).toHaveCount(0);
  await expect(screen.getByText("$ cargo check").first()).toBeVisible();
  const inputsAfterEnd = sent("input").length;
  await terminalInput.focus();
  await page.keyboard.type("nothing");
  assert.equal(sent("input").length, inputsAfterEnd, "an ended terminal takes no input");
  await review("terminal-ended", tile.getByText("Terminal ended", { exact: true }));

  const watched = { ...sessions[0], id: "terminal-watched", address: "terminal-watched", created_at_ms: 5, unresolved_operations: [{ operation_id: "send-1", kind: "send", state: "uncertain" }] };
  sessions.push(watched);
  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await openTerminalTool();
  await tile.getByRole("button", { name: "Atlas running", exact: true }).click();
  await tile.getByText("Watch only", { exact: true }).waitFor();
  assert.equal(tickets().at(-1).body.observe, true, "a terminal with an unresolved action is only watched");
  const inputsWhileWatching = sent("input").length;
  await screen.click();
  await page.keyboard.type("must not send");
  assert.equal(sent("input").length, inputsWhileWatching, "a watched terminal sends nothing");
  assert.equal(sent("resize").filter((frame) => frame.id === watched.id).length, 0, "a watched terminal is never resized");

  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  const attachedBeforeReload = attachments();
  const keptLayout = await page.evaluate(() => localStorage.getItem("goblins-tiles"));
  await expect.poll(() => fixture.uiState.get("goblins-tiles") ?? null).toBe(keptLayout);
  fixture.uiState.set("goblins-tiles", JSON.stringify({ root: { type: "tile", tile: { id: "gone", content: { kind: "terminal", sessionId: "terminal-gone" } } }, maximizedId: null }));
  await page.reload();
  await tile.getByText("Terminal not found", { exact: true }).waitFor();
  assert.equal(attachments(), attachedBeforeReload, "a terminal the engine does not know is never attached");

  fixture.permissions = [
    {
      id: "33333333-3333-4333-8333-333333333333",
      chat_id: "ceo-chat",
      turn_id: ceoTurn.id,
      title: "rm -rf build && cargo test",
      tool_kind: "execute",
      options: [{ index: 0, kind: "allow_once", label: "Run" }, { index: 1, kind: "reject_once", label: "Deny" }],
      created_at_ms: Date.now(),
      expires_at_ms: Date.now() + 300000,
    },
  ];
  const startsBeforeRunCard = starts().length;
  await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click();
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  await commandCenter.getByText("rm -rf build && cargo test", { exact: true }).waitFor();
  await commandCenter.getByRole("button", { name: "Run", exact: true }).click();
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();
  assert.deepEqual(fixture.permissionChoice, { option_index: 0 });
  assert.equal(starts().length, startsBeforeRunCard, "a goblin's description of a command never runs in the owner's shell");

  const stored = await page.evaluate(() => Object.values(localStorage).join("\n"));
  assert.ok(!stored.includes("browser-test-token"), "the token is never stored");
  assert.ok(!stored.includes("fixture-ticket"), "a ticket is never stored");
  assert.ok(sent("attached").every((frame) => new URL(frame.url).search === ""), "no socket address carries a credential");

  assert.deepEqual(errors, []);
  console.log("Terminal browser check passed against the fixture controller: launcher, explicit start, live attach, typing, paste and its limit, resize, scrollback, output as text, close and attach again, engine offline and back, ended, watch only, not found, no credential in an address or storage, both themes at desktop and phone width.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "terminal-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
