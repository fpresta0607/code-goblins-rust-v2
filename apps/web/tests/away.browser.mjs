import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { awayStretch, createFixtureController, isUnservedRoute, origin, sampleAwayReport } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const AWAY_FOR_MS = (3 * 60 + 12) * 60_000;

const fixture = createFixtureController();
const { requests, chats, question } = fixture;
fixture.permissions = [];
question.answer = null;
fixture.isScriptingTurns = true;
const startup = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [startup], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(startup.id, [{ seq: 1, turn_id: startup.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);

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
const report = page.getByRole("group", { name: "While you were away", exact: true });
const heading = page.getByRole("heading", { name: "What are we building?", exact: true });
const posts = (route) => requests.filter((request) => request.path === route);

const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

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

function smallTargets() {
  return [...document.querySelectorAll(".ui button")]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ button, box }) => `${(button.getAttribute("aria-label") ?? button.textContent ?? "").trim().slice(0, 30)} ${Math.round(box.width)}x${Math.round(box.height)}`);
}

async function review(name, shown, inView = []) {
  await page.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      const where = `${name} ${theme} ${label}`;
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await expect(shown, `${where}: shown`).toBeVisible();
      if (inView.length === 0) await shown.scrollIntoViewIfNeeded();
      for (const kept of inView) await expect(kept, `${where}: kept in view`).toBeInViewport();
      await settle();
      for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${where}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${where}: every control is on screen`);
      assert.deepEqual(await page.evaluate(overflowingComposer), [], `${where}: the composer holds its controls`);
      assert.deepEqual(await page.evaluate(wrappedModeWord), [], `${where}: the mode word fits on one line`);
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
  await expect(page.locator('[data-feature="home"]')).toHaveClass(/wall-away/);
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
  await expect(report).toContainText("3h 12m");
  await expect(report).toContainText("Sign in to the registry, needs your sign-in");
  await expect(crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  await review("away-report", report);

  await report.getByRole("button", { name: "Full report", exact: true }).click();
  await expect(report.getByRole("button", { name: "Summary", exact: true })).toHaveAttribute("aria-expanded", "true");
  await expect(report.getByRole("button", { name: "Full report", exact: true })).toHaveCount(0);
  for (const group of ["Finished", "Decided", "Needs you", "Under way", "Spent"]) await expect(report.getByRole("group", { name: group, exact: true })).toBeVisible();
  await expect(report.getByRole("group", { name: "Spent", exact: true })).toContainText("Not reported");
  assert.equal(await report.getByText(/\$|0 spent/).count(), 0, "what was spent reads as not reported, never as zero");
  await expect(report.getByText("Chose v2, for you", { exact: true })).toBeVisible();
  await expect(report.getByText("Chose retry twice, for a goblin", { exact: true })).toBeVisible();
  await review("away-full-report", report, [heading, composer]);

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
  await review("away-changed", report, [heading, composer]);

  await page.reload();
  await report.getByRole("button", { name: "Full report", exact: true }).click();
  await expect(report.getByText("Changed: Use v1 instead", { exact: true })).toBeVisible();
  await expect(report.getByText("Changed: Quarantine it", { exact: true })).toBeVisible();
  await expect(report.getByRole("button", { name: /^Change: / })).toHaveCount(0);
  await report.getByRole("button", { name: "Summary", exact: true }).click();
  await expect(report.getByRole("button", { name: "Full report", exact: true })).toHaveAttribute("aria-expanded", "false");

  await report.getByRole("button", { name: "Got it", exact: true }).click();
  await expect(report).toHaveCount(0);
  await expect(heroField).toBeFocused();
  await page.reload();
  await heroField.waitFor();
  await expect(report).toHaveCount(0);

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

  assert.deepEqual(errors, []);
  console.log(
    "Away browser check passed against the fixture controller: the engine's switch read and flipped once from Shift Tab and the sidebar, nothing raised while Away is on, the report saved before off with nothing offered, a refused switch shown in the engine's words, an unreadable switch shown as an error with its reset, the return report with each section and a decision changed once, both themes at desktop and phone width.",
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
