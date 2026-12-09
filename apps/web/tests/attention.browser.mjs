import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import packageJson from "../package.json" with { type: "json" };
import { SEEN_VERSION_KEY } from "../src/shell/whats-new-model.ts";
import { WHATS_NEW } from "../src/ui/help/help-content.ts";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const RUNNING_NOTE = WHATS_NEW.find((note) => note.version === packageJson.version);
const searchApproval = (operationId, ageMs) => ({ operation_id: operationId, project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: { query: "login" }, created_at_ms: Date.now() + ageMs });
const ceoPermission = () => ({
  id: "33333333-3333-4333-8333-333333333333",
  chat_id: "ceo-chat",
  turn_id: "ceo-startup-v1",
  title: "cargo test login",
  tool_kind: "execute",
  options: [{ index: 0, kind: "allow_once", label: "Run tests" }, { index: 1, kind: "reject_once", label: "Deny" }],
  created_at_ms: Date.now(),
  expires_at_ms: Date.now() + 600_000,
});

function stubPlatform() {
  const read = (key, fallback) => sessionStorage.getItem(key) ?? fallback;
  window.testAttention = { shown: [], asked: 0, focused: 0 };
  Document.prototype.hasFocus = () => read("test-focused", "yes") === "yes";
  window.focus = () => {
    window.testAttention.focused += 1;
  };
  if (read("test-notifications", "present") === "absent") {
    delete window.Notification;
    return;
  }
  window.Notification = class {
    static get permission() {
      return read("test-permission", "default");
    }
    static async requestPermission() {
      window.testAttention.asked += 1;
      sessionStorage.setItem("test-permission", read("test-answer", "granted"));
      return read("test-permission", "default");
    }
    constructor(title, options) {
      Object.assign(this, { title, body: options.body, tag: options.tag, onclick: null, isClosed: false });
      window.testAttention.shown.push(this);
    }
    close() {
      this.isClosed = true;
    }
  };
}

const fixture = fixtureFor("ready");
const { question, approvals } = fixture;
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
const listen = (on, served) => {
  on.on("pageerror", (error) => errors.push(error.message));
  on.on("console", (message) => {
    const { url } = message.location();
    if (message.type() === "error" && !isUnservedRoute(url) && !served.failedOnPurpose.has(url)) errors.push(message.text());
  });
};
listen(page, fixture);
await page.addInitScript(stubPlatform);
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
const settings = page.getByRole("region", { name: "Settings", exact: true });
const alerts = settings.getByRole("group", { name: "Alerts", exact: true });
const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
const expectTitle = (title, label) => expect(page, label).toHaveTitle(title);
const shown = () => page.evaluate(() => window.testAttention.shown.map(({ title, body, tag, isClosed }) => ({ title, body, tag, isClosed })));
const asked = () => page.evaluate(() => window.testAttention.asked);
const setPlatform = (key, value) => page.evaluate(([name, written]) => sessionStorage.setItem(name, written), [key, value]);
const nextPolls = async () => {
  for (let poll = 0; poll < 2; poll += 1) await page.waitForResponse((response) => new URL(response.url()).pathname === "/v2/questions");
};
const setTheme = async (theme, on = page) => {
  await on.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
  await on.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {}))));
};

async function pictureRow(name) {
  await alerts.scrollIntoViewIfNeeded();
  await page.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${name} ${theme}: ${rule}`);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `${name}-${theme}-desktop.png`) });
    }
  }
  await setTheme("night");
}

async function openAfterUpdate(seenVersion) {
  const served = fixtureFor("ready");
  const context = await browser.newContext({
    viewport: VIEWPORTS.desktop,
    serviceWorkers: "block",
    storageState: { cookies: [], origins: seenVersion === null ? [] : [{ origin, localStorage: [{ name: SEEN_VERSION_KEY, value: seenVersion }] }] },
  });
  const opened = await context.newPage();
  listen(opened, served);
  await served.install(opened);
  await opened.goto(origin);
  await opened.getByRole("complementary", { name: "Crew" }).waitFor();
  return opened;
}

function smallTargets() {
  return [...document.querySelectorAll("dialog[open] button")]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ button, box }) => `${button.getAttribute("aria-label") ?? button.textContent} ${Math.round(box.width)}x${Math.round(box.height)}`);
}

async function pictureNote(on, note, name) {
  await on.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    for (const width of ["desktop", "phone"]) {
      const where = `${name} ${theme} ${width}`;
      await on.setViewportSize(VIEWPORTS[width]);
      await expect(on.getByRole("complementary", { name: "Crew" }), where).toHaveCount(width === "phone" ? 0 : 1);
      await setTheme(theme, on);
      await expect(note, where).toBeVisible();
      for (const [rule, offenders] of Object.entries(await on.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${where}: ${rule}`);
      assert.ok(await on.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: no sideways scroll`);
      if (width === "phone") assert.deepEqual(await on.evaluate(smallTargets), [], `${where}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await on.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`) });
      }
    }
  }
  await on.setViewportSize(VIEWPORTS.desktop);
  await expect(on.getByRole("complementary", { name: "Crew" })).toHaveCount(1);
  await setTheme("night", on);
}

async function openSettings() {
  await crew.getByRole("button", { name: "Settings", exact: true }).click();
  await alerts.waitFor();
}

try {
  await page.goto(origin);
  await heroField.waitFor();
  await expectTitle("Goblins", "nothing waits, so the title is plain");

  question.answer = null;
  await expect(crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  await expectTitle("(1) Goblins", "a waiting card puts its count on the title");
  approvals.push(searchApproval("approval-first", 1_000));
  await expectTitle("(2) Goblins", "the title counts every waiting card");

  fixture.away.turnOn();
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  await expectTitle("Goblins", "no count while Away is on");
  fixture.away.switch = { state: "unreadable", reason: "its stored record is not a known switch state" };
  await page.getByRole("alert").filter({ hasText: "Away cannot be read" }).waitFor();
  await expectTitle("Goblins", "no count while Away cannot be read");
  fixture.away.switch = { state: "off" };
  fixture.away.openStretch = null;
  await expectTitle("(2) Goblins", "the count returns when Away is off");

  question.answer = { kind: "skip" };
  approvals.splice(0);
  await expectTitle("Goblins", "the title is plain again at zero");
  assert.equal(await asked(), 0, "nothing asks for notifications on load");

  await openSettings();
  await expect(alerts).toContainText("Notificationsoff");
  await pictureRow("notifications-off");
  await alerts.getByRole("button", { name: "Turn on", exact: true }).click();
  await expect(alerts).toContainText("Notificationson");
  await expect(alerts.getByRole("button")).toHaveCount(0);
  assert.equal(await asked(), 1, "one press asks once");
  await pictureRow("notifications-on");

  await setPlatform("test-focused", "no");
  question.answer = null;
  await expect.poll(shown, { message: "a new card raises one notification while the window is in the background" }).toEqual([
    { title: "Atlas", body: "Which task should run first?", tag: "question:atlas:release-order", isClosed: false },
  ]);
  await nextPolls();
  assert.equal((await shown()).length, 1, "a card already announced is not announced again");

  await page.reload();
  await crew.waitFor();
  await nextPolls();
  assert.deepEqual(await shown(), [], "a reload announces nothing a second time");

  approvals.push(searchApproval("approval-later", 60_000));
  await expect.poll(shown).toEqual([{ title: "Atlas", body: "Asks to run a tool", tag: "approval:approval-later", isClosed: false }]);
  await page.evaluate(() => window.testAttention.shown[0].onclick());
  await commandCenter.locator('[data-feature="approval-card"]').waitFor();
  await expect(commandCenter.getByText("2 of 2")).toBeVisible();
  assert.deepEqual(
    (await shown()).map((notification) => notification.isClosed),
    [true],
    "a press on the notification closes it",
  );
  assert.equal(await page.evaluate(() => window.testAttention.focused), 1, "a press on the notification focuses the app");
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();

  fixture.away.turnOn();
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  fixture.permissions = [ceoPermission()];
  await nextPolls();
  fixture.away.switch = { state: "unreadable", reason: "its stored record is not a known switch state" };
  await page.getByRole("alert").filter({ hasText: "Away cannot be read" }).waitFor();
  await nextPolls();
  assert.equal((await shown()).length, 1, "nothing is announced while Away is on or cannot be read");
  fixture.away.switch = { state: "off" };
  fixture.away.openStretch = null;
  await expect.poll(async () => (await shown()).at(-1)?.tag, { message: "what waits is announced once Away is off" }).toBe("permission:ceo-chat:ceo-startup-v1:33333333-3333-4333-8333-333333333333");
  assert.equal((await shown()).length, 2);

  await setPlatform("test-focused", "yes");
  await crew.getByRole("button", { name: /^Command Center/ }).click();
  await commandCenter.waitFor();
  approvals.push(searchApproval("approval-seen", 120_000));
  await expect(crew.getByRole("button", { name: "Command Center, 4 waiting", exact: true })).toBeVisible();
  await nextPolls();
  await setPlatform("test-focused", "no");
  await nextPolls();
  assert.equal((await shown()).length, 2, "a card that arrives while the owner looks at the Command Center is never announced");
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();

  for (const [platform, word, name] of [
    [["test-permission", "denied"], "blocked", "notifications-blocked"],
    [["test-notifications", "absent"], "not available here", "notifications-unavailable"],
  ]) {
    await setPlatform(...platform);
    await page.reload();
    await openSettings();
    await expect(alerts).toContainText(`Notifications${word}`);
    await expect(alerts.getByRole("button")).toHaveCount(0);
    approvals.push(searchApproval(`approval-${name}`, 180_000));
    await nextPolls();
    assert.deepEqual(await shown(), [], `${word}: nothing is shown and nothing breaks`);
    await pictureRow(name);
  }

  assert.ok(RUNNING_NOTE, `What's New has a note for the running version ${packageJson.version} in src/ui/help/help-content.ts`);
  const { changes } = RUNNING_NOTE;
  const last = changes.length - 1;
  const updated = await openAfterUpdate("2.0.0-0");
  const note = updated.getByRole("dialog", { name: "What's new", exact: true });
  const press = (name) => note.getByRole("button", { name, exact: true });
  const showsChange = async (at, label) => {
    await expect(note.getByRole("heading", { level: 3 }), label).toHaveText(changes[at].title);
    await expect(note.getByText(changes[at].line, { exact: true }), label).toBeVisible();
    await expect(note.getByText(`${at + 1} of ${changes.length}`, { exact: true }), label).toBeVisible();
  };
  await expect(note, "after an update the note for the running version opens by itself").toBeVisible();
  await expect(note.getByText(`Goblins ${RUNNING_NOTE.version}`, { exact: true })).toBeVisible();
  await showsChange(0, "the first change comes first");
  await expect(note.getByRole("heading", { level: 3 }), "one change at a time").toHaveCount(1);
  assert.ok(await note.evaluate((panel) => panel.contains(document.activeElement)), "the note takes focus when it opens");
  await pictureNote(updated, note, "whats-new");

  await updated.keyboard.press("ArrowRight");
  await showsChange(1, "Right moves to the next change");
  await updated.keyboard.press(String(changes.length));
  await showsChange(last, "a number goes to that change");
  await updated.keyboard.press("ArrowLeft");
  await showsChange(last - 1, "Left moves to the previous change");
  await press("Next").click();
  await showsChange(last, "Next moves on");
  await expect(press("Done"), "the last change closes with one action, where Next was").toBeFocused();
  await press("Previous card").click();
  await showsChange(last - 1, "the pager moves back");
  await press("Next card").click();
  await showsChange(last, "the pager moves on");
  await updated.keyboard.press("ArrowRight");
  await showsChange(last, "Right stays on the last change");
  await expect(press("Next")).toHaveCount(0);
  await expect(press("Close"), "Close is there on every change").toBeVisible();
  await pictureNote(updated, note, "whats-new-last");
  await press("Done").click();
  await expect(note).toHaveCount(0);

  await updated.reload();
  await updated.getByRole("complementary", { name: "Crew" }).waitFor();
  await expect(note, "the note is shown once per version").toHaveCount(0);
  await updated.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Settings", exact: true }).click();
  const again = updated.getByRole("region", { name: "Settings", exact: true }).getByRole("button", { name: /^What's new/ });
  await expect(again).toHaveText(`What's newGoblins ${RUNNING_NOTE.version}`);
  await again.click();
  await showsChange(0, "Settings opens the note again from its first change");
  await updated.keyboard.press("2");
  await showsChange(1, "a number moves there");
  await press("Close").click();
  await expect(note, "Close closes from any change").toHaveCount(0);
  await again.click();
  await showsChange(0, "opened again, it starts over");
  await updated.keyboard.press("Escape");
  await expect(note).toHaveCount(0);
  await expect(again).toBeFocused();

  const installed = await openAfterUpdate(null);
  await expect(installed.getByRole("dialog"), "a first launch is not an update").toHaveCount(0);
  assert.equal(await installed.evaluate((key) => localStorage.getItem(key), SEEN_VERSION_KEY), packageJson.version, "the running version is remembered");

  assert.deepEqual(errors, []);
  console.log(
    "Attention browser check passed against the fixture controller: the title carries the waiting count, none while Away is on or unreadable, and is plain at zero; notifications are asked for only from the Settings row, each new card raises one notification naming who asks and the card's title, never again after a reload, never while Away is on or unreadable or while the owner looks at the window, a press focuses the app and opens the Command Center on that card, and a refused or missing platform is said plainly in the row; What's New opens once after an update with the running version's changes one at a time, paged by the card pager, arrows and number keys, closing from the last change or at any time, in both themes at desktop and phone width, never on a first launch, and again from Settings.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "attention-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
