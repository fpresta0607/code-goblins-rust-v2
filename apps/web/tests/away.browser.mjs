import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { awayStretch, createFixtureController, isUnservedRoute, longAwayReport, origin, sampleAwayReport } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const AWAY_FOR_MS = (3 * 60 + 12) * 60_000;
const LONG_REPORT_ROWS = 500;

const fixture = createFixtureController();
const { requests, chats, question } = fixture;
fixture.permissions = [];
question.answer = null;
fixture.isScriptingTurns = true;
const startup = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [startup], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(startup.id, [{ seq: 1, turn_id: startup.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);
chats.push({
  id: "pip-chat",
  name: "Pip",
  title: "Implement login fix",
  kind: "codex",
  cwd: "/projects/atlas",
  model: null,
  created_at_ms: 3,
  updated_at_ms: 4,
  turns: [{ id: "pip-turn", session_id: "pip-session", state: "completed", text: "Fix the login tests.", created_at_ms: 3, updated_at_ms: 4 }],
  takeovers: [],
});
fixture.tasks.push({
  id: "login-quest",
  project_id: "atlas",
  title: "Login tests",
  state: "ready",
  worktree: null,
  worktree_project_id: "atlas-worktree",
  steps: [{ id: "implement", kind: "implement", state: "completed", chat_id: "pip-chat" }],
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
  if (message.type() !== "error") return;
  if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
  errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const composer = page.locator("[data-mode]");
const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
const modeButton = (name) => page.getByRole("button", { name, exact: true });
const awayRow = (name) => crew.getByRole("button", { name, exact: true });
const report = page.getByRole("dialog", { name: "While you were away", exact: true });
const posts = (route) => requests.filter((request) => request.path === route);

const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = async () => {
  await page.waitForFunction(() => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim())));
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await page.waitForFunction(() => [...document.images].every((image) => image.complete));
};

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function overflowingComposer() {
  const frame = document.querySelector("[data-mode]").getBoundingClientRect();
  return [...document.querySelectorAll("[data-mode] button")]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < frame.left - 1 || box.right > frame.right + 1))
    .map(({ button }) => (button.getAttribute("aria-label") ?? button.textContent ?? "").trim());
}

function wrappedModeWord() {
  const button = document.querySelector("[data-mode] button[title='Shift Tab']");
  if (!button) return [];
  const words = document.createRange();
  words.selectNodeContents(button);
  const lines = new Set([...words.getClientRects()].filter((box) => box.width > 0).map((box) => Math.round(box.top)));
  return lines.size > 1 ? [button.textContent.trim()] : [];
}

function panelMargins() {
  const panel = document.querySelector("dialog[open]");
  if (!panel) return [];
  const box = panel.getBoundingClientRect();
  const sides = { left: box.left, right: innerWidth - box.right, top: box.top, bottom: innerHeight - box.bottom };
  const isPhone = innerWidth < 768;
  return [
    ...(Math.abs(sides.left - sides.right) > 1 ? [`left ${sides.left} against right ${sides.right}`] : []),
    ...(Math.abs(sides.top - sides.bottom) > 1 ? [`top ${sides.top} against bottom ${sides.bottom}`] : []),
    ...(isPhone && (sides.left !== 0 || sides.top !== 0) ? ["at phone width the panel fills the screen"] : []),
    ...(!isPhone && (sides.left < 32 || sides.top < 32) ? ["the panel keeps a margin of at least 32px"] : []),
    ...(panel.scrollHeight > panel.clientHeight + 1 ? ["the panel scrolls inside its body, not as a whole"] : []),
  ];
}

function smallTargets() {
  return [...document.querySelectorAll(".ui button")]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ button, box }) => `${(button.getAttribute("aria-label") ?? button.textContent ?? "").trim().slice(0, 30)} ${Math.round(box.width)}x${Math.round(box.height)}`);
}

async function review(name, shown) {
  await page.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      const where = `${name} ${theme} ${label}`;
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await expect(shown, `${where}: shown`).toBeVisible();
      await shown.scrollIntoViewIfNeeded();
      await settle();
      for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${where}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${where}: every control is on screen`);
      assert.deepEqual(await page.evaluate(overflowingComposer), [], `${where}: the composer holds its controls`);
      assert.deepEqual(await page.evaluate(wrappedModeWord), [], `${where}: the mode word fits on one line`);
      assert.deepEqual(await page.evaluate(panelMargins), [], `${where}: the report panel sits with even margins`);
      if (label === "phone") assert.deepEqual(await page.evaluate(smallTargets), [], `${where}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
}

try {
  await page.goto(origin);
  await heroField.waitFor();

  await expect(composer).toHaveAttribute("data-mode", "ask");
  await expect(modeButton("Mode: Ask first. Shift Tab switches")).toBeEnabled();
  await expect(awayRow("Away")).toHaveAttribute("aria-pressed", "false");
  await expect(crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  await expect(page.locator('[data-feature="alert"]')).toBeVisible();
  await expect(report).toHaveCount(0);
  assert.equal(requests.length, 0, "reading the switch writes nothing");
  await review("away-off", composer);

  await heroField.focus();
  await page.keyboard.press("Shift+Tab");
  await expect(composer).toHaveAttribute("data-mode", "away");
  await expect(heroField).toBeFocused();
  assert.equal(posts("/v2/away/on").length, 1, "Shift Tab turns Away on through the engine once");
  await expect(awayRow("Away")).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator('[data-feature="wall"]')).toHaveAttribute("data-scene", "afk");
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: /waiting/ })).toHaveCount(0);
  await expect(page.locator('[data-feature="alert"]')).toHaveCount(0);
  await review("away-on", composer);
  await page.reload();
  await expect(composer).toHaveAttribute("data-mode", "away");
  assert.equal(posts("/v2/away/on").length, 1, "a reload reads the engine's switch and sends nothing");

  const stretch = fixture.away.switch.stretch;
  fixture.away.switch = { state: "turning_off", stretch, ending: { ended_at_ms: Date.now(), turned_off_by: { by: "owner_api" } } };
  await expect(modeButton("Mode: Away is saving its report")).toBeDisabled();
  await expect(awayRow("Saving report")).toBeDisabled();
  await expect(composer).toHaveAttribute("data-mode", "saving");
  await expect(page.getByRole("status").filter({ hasText: "Away is saving its report" })).toBeVisible();
  await heroField.focus();
  await page.keyboard.press("Shift+Tab");
  await expect(heroField).toBeFocused();
  assert.equal(posts("/v2/away/off").length, 0, "nothing is offered while the report is saved");
  await review("away-saving", composer);


  fixture.away.nextReport = sampleAwayReport();
  fixture.away.awayForMs = AWAY_FOR_MS;
  fixture.away.save({ ...stretch, since_ms: Date.now() - AWAY_FOR_MS }, false);
  fixture.away.switch = { state: "off" };
  fixture.away.openStretch = null;
  await report.waitFor();
  await expect(composer).toHaveAttribute("data-mode", "ask");
  await expect(report.getByRole("heading", { name: "Welcome back", exact: true })).toBeVisible();
  await expect(report).toContainText("Away for 3h 12m");
  assert.deepEqual(
    (await report.locator("h3").allTextContents()).map((text) => text.trim()),
    ["Needs you2", "Finished2", "Decided7", "Under way1", "Spent"],
    "what needs the owner comes first, then what finished, what was decided, what is under way and what was spent",
  );
  const needs = report.getByRole("region", { name: /^Needs you/ });
  await expect(needs.getByRole("listitem")).toHaveText([/Sign in to the registry\s*CEO, needs your sign-in/, /Export speed\s*Atlas, waiting to land/]);
  await expect(needs.getByRole("listitem").nth(1).locator("img")).toHaveCount(0);
  const finished = report.getByRole("region", { name: /^Finished/ }).getByRole("listitem");
  await expect(finished).toHaveText([/Login tests\s*Pip, Atlas, merged/, /Export speed\s*Atlas, the branch changed after it was checked/]);
  await expect(finished.first().locator("img")).toHaveCount(1);
  await expect(finished.nth(1).locator("img")).toHaveCount(0);
  await expect(report.getByRole("region", { name: /^Under way/ }).getByRole("listitem")).toHaveText([/Docs update\s*Wren, Studio, implementing/]);
  const decided = report.getByRole("region", { name: /^Decided/ });
  for (const line of [/Merge started\s*Atlas, in your name/, /Answered a permission request\s*Pip, in your name/, /Approved a connector call\s*Github, Atlas, in your name/, /Message to the CEO\s*Ship it once the checks pass\./, /An action this screen does not know/]) {
    await expect(decided.getByRole("listitem").filter({ hasText: line })).toHaveCount(1);
  }
  await expect(needs.getByRole("listitem").first().locator("img")).toHaveCount(1);
  await expect(needs.getByRole("button", { name: /^Command Center/ })).toHaveCount(1);
  await expect(report.getByRole("region", { name: /^Spent/ })).toContainText("Not reported");
  assert.equal(await report.getByText(/\$|0 spent/).count(), 0, "what was spent reads as not reported, never as zero");
  await expect(report.getByText("Chose v2, for you", { exact: true })).toBeVisible();
  await expect(report.getByText("Chose retry twice, for Pip", { exact: true })).toBeVisible();
  assert.ok(await report.evaluate((panel) => panel.contains(document.activeElement)), "the panel takes focus when it opens");
  for (let press = 0; press < 12; press += 1) {
    await page.keyboard.press("Tab");
    assert.ok(await report.evaluate((panel) => panel.contains(document.activeElement)), "focus stays in the panel while it is open");
  }
  await expect(crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  await review("away-report", report);

  await report.getByRole("button", { name: "Change: Which schema?", exact: true }).click();
  const changeField = report.getByRole("textbox", { name: "Your change", exact: true });
  await expect(changeField).toBeFocused();
  await expect(report.getByText("v2 keeps the old readers working.", { exact: true })).toBeVisible();
  await changeField.fill("Use v1 instead");
  await changeField.press("Enter");
  await report.getByText("Changed: Use v1 instead", { exact: true }).waitFor();
  await expect(report.getByRole("button", { name: "Change: Which schema?", exact: true })).toHaveCount(0);
  await expect(changeField).toHaveCount(0);
  assert.deepEqual(posts("/v2/away/decisions/4/change").map((request) => request.body), [{ text: "Use v1 instead" }], "a decision is changed once");

  fixture.away.changes.set(5, { seq: 9, decision_seq: 5, text: "Quarantine it", changed_at_ms: 1 });
  await report.getByRole("button", { name: "Change: Retry the flaky checkout test?", exact: true }).click();
  await report.getByRole("textbox", { name: "Your change", exact: true }).fill("Retry once");
  await report.getByRole("button", { name: "Send", exact: true }).click();
  await report.getByText("this decision was already changed with other words", { exact: true }).waitFor();
  assert.equal(posts("/v2/away/decisions/5/change").length, 1, "a refused change is sent once and not repeated");
  await report.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(report.getByRole("button", { name: "Change: Retry the flaky checkout test?", exact: true })).toBeFocused();
  await review("away-changed", report);

  await page.keyboard.press("Escape");
  await expect(report).toHaveCount(0);
  await page.reload();
  await heroField.waitFor();
  await expect(report).toHaveCount(0);

  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  await page.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("away");
  const again = launcher.getByRole("button", { name: /^Away report/ });
  await again.click();
  await report.waitFor();
  await expect(report.getByText("Changed: Use v1 instead", { exact: true })).toBeVisible();
  await expect(report.getByText("Changed: Quarantine it", { exact: true })).toBeVisible();
  await expect(report.getByRole("button", { name: /^Change: / })).toHaveCount(0);
  await report.getByRole("button", { name: "Close", exact: true }).click();
  await expect(report).toHaveCount(0);
  await expect(again).toBeFocused();
  await again.click();
  await report.getByRole("button", { name: /^Command Center/ }).click();
  await expect(report).toHaveCount(0);
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  await commandCenter.getByText("Which task should run first?").first().waitFor();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Close tile", exact: true }).click();
  await crew.getByRole("button", { name: "New quest", exact: true }).click();
  await heroField.waitFor();
  fixture.away.nextReport = {};

  fixture.away.staleSwitch = { state: "off" };
  fixture.away.openStretch = awayStretch("away-9", Date.now() - AWAY_FOR_MS);
  fixture.away.switch = { state: "unreadable", reason: "its stored record is not a known switch state" };
  await modeButton("Mode: Ask first. Shift Tab switches").click();
  await page.getByRole("alert").filter({ hasText: "Away cannot be read, so nothing is decided or landed until you reset it" }).waitFor();
  await expect(page.getByText(/the owner resets it|his own app/)).toHaveCount(0);
  assert.equal(posts("/v2/away/on").length, 2, "a refused switch is sent once and not repeated");
  await expect(modeButton("Away cannot be read: reset Away")).toBeEnabled();
  await expect(awayRow("Reset Away")).toBeEnabled();
  await expect(composer).toHaveAttribute("data-mode", "unreadable");
  await expect(awayRow("Away")).toHaveCount(0);
  await expect(page.getByRole("button", { name: /waiting/ })).toHaveCount(0);
  await review("away-unreadable", composer);

  await awayRow("Reset Away").click();
  await expect(composer).toHaveAttribute("data-mode", "ask");
  assert.equal(posts("/v2/away/off").length, 1, "resetting is the owner's one off, sent once");
  await report.waitFor();
  await expect(report).toContainText("Saved when Away was reset");
  await expect(report.getByRole("region", { name: /^Needs you/ })).toContainText("Nothing needs you");
  await expect(report.getByRole("region", { name: /^Needs you/ }).getByRole("button")).toHaveCount(0);
  await review("away-report-quiet", report);
  await page.keyboard.press("Escape");
  await expect(report).toHaveCount(0);

  const long = longAwayReport(LONG_REPORT_ROWS);
  long.done_through_owner_api[0] = { at_ms: Date.now(), kind: "message_to_ceo", chat_id: "ceo-chat", turn_id: "owner-9", text: "**Ship** it <b>now</b>\n<script>alert(1)</script>" };
  fixture.away.nextReport = long;
  await awayRow("Away").click();
  await expect(awayRow("Away")).toHaveAttribute("aria-pressed", "true");
  await awayRow("Away").click();
  await report.waitFor();
  await expect(report.getByRole("region", { name: /^Decided/ }).getByRole("listitem")).toHaveCount(2 * LONG_REPORT_ROWS);
  for (const note of long.notes) await expect(report.getByText(note, { exact: true })).toBeVisible();
  await expect(report.getByText("**Ship** it <b>now</b> <script>alert(1)</script>", { exact: true })).toBeVisible();
  assert.equal(await report.locator("b, script").count(), 0, "a message to the CEO is shown as its own words, never as markup");
  const body = report.locator(".overflow-y-auto");
  assert.ok(await body.evaluate((scroller) => scroller.scrollHeight > 4 * scroller.clientHeight), "several hundred rows scroll inside the panel");
  await body.evaluate((scroller) => scroller.scrollTo({ top: scroller.scrollHeight }));
  await expect(report.getByRole("region", { name: /^Spent/ })).toBeInViewport();
  await expect(report.getByRole("heading", { name: "Welcome back", exact: true })).toBeInViewport();
  await body.evaluate((scroller) => scroller.scrollTo({ top: 0 }));
  await review("away-report-long", report);
  await page.keyboard.press("Escape");
  await expect(report).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    "Away browser check passed against the fixture controller: the engine's switch read and flipped once from Shift Tab and the sidebar, nothing raised while Away is on, the report saved before off with nothing offered, a refused switch sent once and told in plain words, an unreadable switch shown as an error with its reset, the return report as one centered panel with focus kept in it, what needs you first with one way to it, a decision changed once, every act and merge the engine reports in plain words, an unknown act as one line, the engine's notes, a thousand rows scrolling inside the panel, the last report opened again from the launcher, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "away-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
