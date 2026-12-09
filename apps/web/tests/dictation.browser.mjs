import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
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

try {
  await page.goto(origin);
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  await pip.getByText("The refresh timer starts after the token has expired.", { exact: true }).waitFor();
  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  await center.getByText("Nothing needs you", { exact: true }).waitFor();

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

  await center.getByText("Nothing needs you", { exact: true }).click();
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
  const uploads = fixture.speechUploads.length;
  await holdShortcut();
  await releaseShortcut();
  await expect(lines.filter({ hasText: "Listening" })).toHaveCount(0);
  assert.equal(fixture.speechUploads.length, uploads, "the shortcut does nothing while a terminal has the keys");

  assert.deepEqual(errors, []);
  console.log("Dictation browser check passed against the fixture controller: Ctrl Shift Space held anywhere dictates into the focused tile's composer, the CEO's when no tile or a tile without a composer has focus, the button toggles it, the state shows on that composer only, an unconfigured engine is reported there, and a focused terminal keeps the keys.");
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
