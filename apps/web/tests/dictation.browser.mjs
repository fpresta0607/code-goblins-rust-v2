import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { awayStretch, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const HEARD = "rerun the login suite";
const fixture = fixtureFor("crew");
fixture.sessions.push({ ...fixture.sessions[0], id: "terminal-atlas", address: "terminal-terminal-atlas", created_at_ms: 1, updated_at_ms: 1 });
fixture.speech = { isReady: true, heard: HEARD };
const errors = [];
const browser = await chromium.launch({
  headless: true,
  executablePath: process.env.GOBLINS_TEST_CHROMIUM,
  args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"],
});
const context = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
await context.grantPermissions(["microphone"], { origin });
const page = await context.newPage();
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const ceo = page.getByRole("region", { name: "CEO", exact: true });
const pip = page.getByRole("region", { name: "Login tests", exact: true });
const center = page.getByRole("region", { name: "Command Center", exact: true });
const launcher = page.getByRole("region", { name: "New tile", exact: true });
const pipField = pip.getByRole("textbox", { name: "Message Pip", exact: true });
const ceoField = ceo.getByRole("textbox", { name: "Tell the CEO", exact: true });
const lines = page.locator("[data-feature='dictation']");
const dictate = (pane) => pane.getByRole("button", { name: "Dictate", exact: true });
const holdShortcut = async () => {
  await page.keyboard.down("Control");
  await page.keyboard.down("Shift");
  await page.keyboard.down("Space");
};
const releaseShortcut = async () => {
  await page.keyboard.up("Space");
  await page.keyboard.up("Shift");
  await page.keyboard.up("Control");
};
const setTheme = async (theme) => {
  await page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
  await page.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {}))));
};
const recordFor = () => page.waitForTimeout(900);
const POLLED = { timeout: 15_000 };
const ceoComposer = ceo.locator("[data-mode]");
const edgeOf = (composer) =>
  composer.evaluate((node) => {
    const style = getComputedStyle(node);
    return `${style.borderColor} ${style.backgroundImage} ${style.boxShadow}`;
  });
const AWAY_STATES = [
  { name: "on", state: { state: "on", stretch: awayStretch("away-dictation") }, mode: "away" },
  { name: "turning off", state: { state: "turning_off", stretch: awayStretch("away-dictation"), ending: { ended_at_ms: Date.now(), turned_off_by: { by: "owner_api" } } }, mode: "saving" },
  { name: "unreadable", state: { state: "unreadable", reason: "its stored record is not a known switch state" }, mode: "unreadable" },
  { name: "off", state: { state: "off" }, mode: "ask" },
];

try {
  await page.goto(origin);
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  await pip.getByText("The refresh timer starts after the token has expired.", { exact: true }).waitFor();
  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  await center.getByText("Decisions wait here", { exact: true }).waitFor();

  await pip.getByText("The refresh timer starts after the token has expired.", { exact: true }).click();
  await holdShortcut();
  await expect(pip.locator("[data-feature='dictation']")).toHaveText("Listening");
  await expect(lines).toHaveCount(1);
  await expect(dictate(pip)).toHaveAttribute("aria-pressed", "true");
  await expect(dictate(ceo)).toHaveAttribute("aria-pressed", "false");
  await recordFor();
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `listening ${theme}: ${rule}`);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `dictation-listening-${theme}.png`) });
    }
  }
  await setTheme("night");
  await releaseShortcut();
  await expect(pipField).toHaveValue(HEARD);
  await expect(lines).toHaveCount(0);
  await expect(ceoField).toHaveValue("");
  assert.equal(fixture.speechUploads.length, 1, "one recording is sent for one hold");
  assert.ok(fixture.speechUploads[0] > 44, "the recording carries sound after its header");

  await ceo.getByText("The workshop is open.", { exact: true }).click();
  await holdShortcut();
  await expect(ceo.locator("[data-feature='dictation']")).toHaveText("Listening");
  await recordFor();
  await releaseShortcut();
  await expect(ceoField).toHaveValue(HEARD);
  await expect(pipField).toHaveValue(HEARD);

  await center.getByText("Decisions wait here", { exact: true }).click();
  await holdShortcut();
  await expect(ceo.locator("[data-feature='dictation']")).toHaveText("Listening");
  await recordFor();
  await releaseShortcut();
  await expect(ceoField).toHaveValue(`${HEARD} ${HEARD}`);

  await dictate(pip).click();
  await expect(pip.locator("[data-feature='dictation']")).toHaveText("Listening");
  await recordFor();
  await dictate(pip).click();
  await expect(pipField).toHaveValue(`${HEARD} ${HEARD}`);
  assert.equal(fixture.requests.filter((request) => request.path.endsWith("/queue")).length, 0, "dictation fills a draft and sends nothing");

  for (const { name, state, mode } of AWAY_STATES) {
    fixture.away.switch = state;
    await expect(ceoComposer, `the composer shows Away ${name}`).toHaveAttribute("data-mode", mode, POLLED);
    await ceoField.fill("");
    const edge = await edgeOf(ceoComposer);
    await ceo.getByText("The workshop is open.", { exact: true }).click();
    await holdShortcut();
    await expect(ceo.locator("[data-feature='dictation']")).toHaveText("Listening");
    await expect(ceoComposer).toHaveAttribute("data-mode", mode);
    assert.equal(await edgeOf(ceoComposer), edge, `Away ${name}: listening leaves the composer's outline as Away draws it`);
    if (output && name === "on") {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, "dictation-listening-away-night.png") });
    }
    await recordFor();
    await releaseShortcut();
    await expect(ceoField, `dictation fills the composer with Away ${name}`).toHaveValue(HEARD);
  }

  fixture.speech = { isReady: false, heard: HEARD };
  await pip.getByText("The refresh timer starts after the token has expired.", { exact: true }).click();
  await holdShortcut();
  await releaseShortcut();
  await expect(pip.locator("[data-feature='dictation']")).toHaveText("Local speech model is not configured.");
  await expect(ceo.locator("[data-feature='dictation']")).toHaveCount(0);
  fixture.speech = { isReady: true, heard: HEARD };

  await center.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Terminal", exact: true }).click();
  const terminal = page.getByRole("region", { name: "Terminal", exact: true });
  await terminal.getByRole("button", { name: "Atlas running", exact: true }).click();
  await terminal.locator(".xterm").waitFor();
  await expect.poll(() => page.evaluate(() => document.activeElement?.closest(".xterm") !== null), { message: "the live terminal takes the keys" }).toBe(true);
  fixture.question.answer = null;
  const selected = center.getByRole("radio", { name: /^Run checks/ });
  await expect(selected).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("2");
  await expect(selected).toHaveAttribute("aria-checked", "true");
  const uploads = fixture.speechUploads.length;
  await holdShortcut();
  await releaseShortcut();
  await expect(lines.filter({ hasText: "Listening" })).toHaveCount(0);
  assert.equal(fixture.speechUploads.length, uploads, "the shortcut does nothing while a terminal has the keys");

  await center.getByRole("radio", { name: "Other" }).click();
  const answer = center.getByLabel("Your answer", { exact: true });
  await page.evaluate(() => {
    const start = MediaRecorder.prototype.start;
    MediaRecorder.prototype.start = function (...args) {
      this.addEventListener("dataavailable", (event) => {
        if (event.data.size > 0) window.hasRecordedAnswer = true;
      });
      return start.apply(this, args);
    };
  });
  await answer.focus();
  await holdShortcut();
  await expect(center.locator("[data-feature='dictation']")).toContainText("Listening");
  await page.waitForFunction(() => window.hasRecordedAnswer);
  await releaseShortcut();
  await expect(answer).toHaveValue(HEARD, POLLED);
  await center.getByRole("button", { name: "Send decision" }).click();
  await expect(selected).toHaveCount(0);
  assert.deepEqual(fixture.question.answer, { kind: "custom", text: HEARD });

  const planFixture = fixtureFor("reviewing-plan");
  planFixture.speech = { isReady: true, heard: HEARD };
  const planContext = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
  await planContext.grantPermissions(["microphone"], { origin });
  const planPage = await planContext.newPage();
  planPage.on("pageerror", (error) => errors.push(error.message));
  await planFixture.install(planPage);
  await planPage.goto(origin);
  await planPage.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await planPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click(POLLED);
  const plan = planPage.locator('[data-feature="plan-card"]');
  const notesPanel = plan.getByRole("complementary", { name: "Your notes", exact: true });
  const noteField = notesPanel.getByRole("textbox", { name: "Add a note", exact: true });
  await plan.getByRole("button", { name: /^Retry failed charges/ }).click(POLLED);
  await expect(noteField).toBeFocused();
  await expect(notesPanel.getByRole("button", { name: "Dictate", exact: true })).toBeEnabled();
  await planPage.keyboard.down("Control");
  await planPage.keyboard.down("Shift");
  await planPage.keyboard.down("Space");
  await expect(notesPanel.locator("[data-feature='dictation']")).toHaveText("Listening");
  await expect(notesPanel.getByRole("button", { name: "Dictate", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(planPage.getByRole("region", { name: "CEO", exact: true }).locator("[data-feature='dictation']")).toHaveCount(0);
  await planPage.waitForTimeout(900);
  if (output) {
    await mkdir(output, { recursive: true });
    await planPage.screenshot({ path: path.join(output, "dictation-plan-note-night.png") });
  }
  await planPage.keyboard.up("Space");
  await planPage.keyboard.up("Shift");
  await planPage.keyboard.up("Control");
  await expect(noteField, "the held shortcut dictates into a focused note field").toHaveValue(HEARD);
  assert.equal(planFixture.requests.filter((request) => request.path.endsWith("/revise")).length, 0, "a dictated note sends nothing");

  assert.deepEqual(errors, []);
  console.log("Dictation browser check passed against the fixture controller: Ctrl Shift Space held anywhere dictates into the focused tile's composer, the CEO's when no tile or a tile without a composer has focus, the button toggles it, it works in every Away state without touching the outline, a focused plan note field takes it too, the state shows on that field only, an unconfigured engine is reported there, and a focused terminal keeps the keys.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "dictation-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
