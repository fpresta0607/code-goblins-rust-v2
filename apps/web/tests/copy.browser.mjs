import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addProjectFiles, fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const SENTINEL = "nothing copied yet";
const COPIED_NOTE_STAY_MS = 2000;
const PIP_LINE = "The refresh timer starts after the token has expired.";
const fixture = fixtureFor("crew");
addProjectFiles(fixture);
fixture.sessions.push({ ...fixture.sessions[0], id: "terminal-atlas", address: "terminal-terminal-atlas", created_at_ms: 1, updated_at_ms: 1 });
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const context = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin });
const page = await context.newPage();
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const ceo = page.getByRole("region", { name: "CEO", exact: true });
const pip =page.getByRole("region", { name: "Login tests", exact: true });
const center = page.getByRole("region", { name: "Command Center", exact: true });
const launcher = page.getByRole("region", { name: "New tile", exact: true });
const pipField = pip.getByRole("textbox", { name: "Message Pip", exact: true });
const notes = page.getByRole("status").filter({ hasText: /^Copied$/ });
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
const resetClipboard = () => page.evaluate((text) => navigator.clipboard.writeText(text), SENTINEL);
const dragAcross = async (locator, from = 0.02, to = 0.98) => {
  await page.evaluate(() => document.getSelection()?.removeAllRanges());
  const box = await locator.boundingBox();
  const y = box.y + Math.min(box.height / 2, 8);
  await page.mouse.move(box.x + box.width * from, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to, y, { steps: 10 });
  await page.mouse.up();
};
const expectCopied = async (pattern, label) => {
  await expect.poll(clipboard, { message: label }).toMatch(pattern);
  await expect(notes).toHaveCount(1);
  await expect(notes).toHaveCount(0);
};
const expectNothingCopied = async (label) => {
  await expect(notes).toHaveCount(0);
  assert.equal(await clipboard(), SENTINEL, label);
};
const setTheme = async (theme) => {
  await page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
  await page.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {}))));
};

try {
  await page.goto(origin);
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  const pipLine = pip.getByText(PIP_LINE, { exact: true });
  await pipLine.waitFor();
  await resetClipboard();

  await dragAcross(pipLine);
  await expect.poll(clipboard, { message: "releasing a selection in the stream copies it" }).toMatch(/refresh timer starts after the token/);
  await expect(notes).toHaveCount(1);
  assert.equal(await notes.evaluate((note) => note.getAnimations()[0].effect.getTiming().duration), COPIED_NOTE_STAY_MS, "the note stays its full time in the built app");
  for (const theme of ["night", "light"]) {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await setTheme(theme);
    await resetClipboard();
    await dragAcross(pipLine);
    await expect(notes).toHaveCount(1);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `copied-line-${theme}.png`) });
    }
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `copied line ${theme}: ${rule}`);
    await expect(notes).toHaveCount(0);
    await page.emulateMedia({ reducedMotion: null });
  }
  await setTheme("night");

  await resetClipboard();
  await pipLine.click();
  await expectNothingCopied("a plain click copies nothing");

  await resetClipboard();
  await pipField.fill("A draft that stays in the composer");
  await dragAcross(pipField, 0.2, 0.8);
  await expectNothingCopied("a selection inside the composer copies nothing");
  await pipField.press("Control+a");
  await pipField.press("Control+c");
  await expect.poll(clipboard, { message: "the keyboard copy keeps working" }).toBe("A draft that stays in the composer");
  await pipField.fill("");

  const ceoFoot = ceo.locator("[data-feature='message-foot']");
  await expect(ceoFoot, "the CEO's finished message ends with one foot").toHaveCount(1);
  await expect(ceoFoot.getByRole("img", { name: "CEO", exact: true })).toBeVisible();
  await expect(pip.locator("[data-feature='message-foot']"), "a turn that still runs has no foot").toHaveCount(0);
  await resetClipboard();
  await ceoFoot.getByRole("button", { name: "Copy", exact: true }).click();
  await expectCopied(/^The workshop is open\.$/, "Copy on a finished message copies its words and says so");

  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  const nothing = center.getByText("Nothing needs you", { exact: true });
  await nothing.waitFor();
  await resetClipboard();
  await dragAcross(center.locator("header h2"));
  await expectNothingCopied("dragging a tile's title copies nothing");
  await dragAcross(nothing);
  await expectCopied(/needs you/, "a card's text is copied");

  await center.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Files", exact: true }).click();
  const files = page.getByRole("region", { name: "Files", exact: true });
  await files.getByRole("button", { name: /^Atlas/ }).click();
  await files.getByRole("button", { name: /^src/ }).click();
  await files.getByRole("button", { name: /^auth/ }).click();
  await files.getByRole("button", { name: /^session\.rs/ }).click();
  const code = files.locator("pre").first();
  await code.waitFor();
  await resetClipboard();
  await dragAcross(code, 0.01, 0.6);
  await expectCopied(/use crate/, "a file's text is copied");

  await files.getByRole("button", { name: "Close tile", exact: true }).click();
  await center.getByRole("button", { name: "Close tile", exact: true }).click();
  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Terminal", exact: true }).click();
  const terminal = page.getByRole("region", { name: "Terminal", exact: true });
  await terminal.getByRole("button", { name: "Atlas running", exact: true }).click();
  const rows = terminal.locator(".xterm-rows > div");
  await expect(rows.nth(1)).toContainText("cargo check");
  await resetClipboard();
  await dragAcross(rows.nth(1), 0, 0.3);
  await expectCopied(/^\$ cargo ch/, "a terminal's selection is copied");

  fixture.chats.find((chat) => chat.id === "pip-chat").turns[0].state = "completed";
  const pipFoot = pip.locator("[data-feature='message-foot']");
  await pipFoot.waitFor();
  await expect(pipFoot.getByRole("img", { name: "Pip", exact: true })).toBeVisible();
  await resetClipboard();
  await pipFoot.getByRole("button", { name: "Copy", exact: true }).click();
  await expectCopied(/^The refresh timer starts after the token has expired\.$/, "a goblin's finished message is copied the same way");

  assert.deepEqual(errors, []);
  console.log("Copy browser check passed against the fixture controller: releasing a pointer selection copies it from the stream, a card, a file and a terminal, and Copy on a finished message copies its words, with one quiet line that leaves on its own in both themes and with reduced motion; a click, a selection in the composer and a dragged title copy nothing, and the keyboard copy still works.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "copy-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
