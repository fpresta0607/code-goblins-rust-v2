import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect, firefox, webkit } from "@playwright/test";
import { addProjectFiles, fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const ENGINES = { chromium, firefox, webkit };
const CLIPBOARD_GRANTS = { chromium: ["clipboard-read", "clipboard-write"], firefox: [], webkit: ["clipboard-read"] };
const engine = process.env.GOBLINS_TEST_ENGINE ?? "chromium";
assert.ok(Object.hasOwn(ENGINES, engine), `GOBLINS_TEST_ENGINE is one of ${Object.keys(ENGINES).join(", ")}`);
const output = process.env.GOBLINS_SCREENSHOT_DIR;
const SENTINEL = "nothing copied yet";
const COPIED_NOTE_STAY_MS = 2000;
const PIP_LINE = "The refresh timer starts after the token has expired.";
const fixture = fixtureFor("crew");
addProjectFiles(fixture);
fixture.sessions.push({ ...fixture.sessions[0], id: "terminal-atlas", address: "terminal-terminal-atlas", created_at_ms: 1, updated_at_ms: 1 });
const errors = [];
const browser = await ENGINES[engine].launch({ headless: true, executablePath: engine === "chromium" ? process.env.GOBLINS_TEST_CHROMIUM : undefined });
const context = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
await context.grantPermissions(CLIPBOARD_GRANTS[engine], { origin });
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
const refusals = page.getByRole("alert").filter({ hasText: /^Not copied$/ });
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
const resetClipboard = () => page.evaluate((text) => navigator.clipboard.writeText(text), SENTINEL);
const refuseWrites = (isEventCopyRefused) =>
  page.evaluate((isRefused) => {
    navigator.clipboard.writeText = () => Promise.reject(new DOMException("Clipboard write was blocked due to lack of user activation.", "NotAllowedError"));
    if (isRefused) document.execCommand = () => false;
  }, isEventCopyRefused);
const allowWrites = () =>
  page.evaluate(() => {
    delete navigator.clipboard.writeText;
    delete document.execCommand;
  });
const firstLineOf = (locator) =>
  locator.evaluate((element) => {
    const range = document.createRange();
    range.selectNodeContents(element);
    const { x, y, width, height } = range.getClientRects()[0];
    return { x, y, width, height };
  });
const dragAcross = async (box, from = 0.02, to = 0.98) => {
  await page.evaluate(() => document.getSelection()?.removeAllRanges());
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width * from, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * to, y, { steps: 10 });
  await page.mouse.up();
};
const expectCopied = async (pattern, label, source) => {
  await expect.poll(clipboard, { message: label }).toMatch(pattern);
  expect(await source.innerText(), `${label}, and nothing from outside it`).toContain(await clipboard());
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

  await dragAcross(await firstLineOf(pipLine));
  await expect.poll(clipboard, { message: "releasing a selection in the stream copies it" }).toMatch(/refresh timer starts after the token/);
  await expect(notes).toHaveCount(1);
  assert.equal(await notes.evaluate((note) => note.getAnimations()[0].effect.getTiming().duration), COPIED_NOTE_STAY_MS, "the note stays its full time in the built app");
  for (const theme of ["night", "light"]) {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await setTheme(theme);
    await resetClipboard();
    await dragAcross(await firstLineOf(pipLine));
    await expect(notes).toHaveCount(1);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `copied-line-${engine}-${theme}.png`) });
    }
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `copied line ${theme}: ${rule}`);
    await expect(notes).toHaveCount(0);

    await resetClipboard();
    await refuseWrites(true);
    await dragAcross(await firstLineOf(pipLine));
    await expect(refusals).toHaveCount(1);
    if (output) await page.screenshot({ path: path.join(output, `not-copied-${engine}-${theme}.png`) });
    const refused = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(refused)) assert.deepEqual(offenders, [], `refused copy ${theme}: ${rule}`);
    await expect(refusals).toHaveCount(0);
    await allowWrites();
    await expectNothingCopied(`a copy the browser refuses says so and claims nothing in ${theme}`);
    await page.emulateMedia({ reducedMotion: null });
  }
  await setTheme("night");

  await resetClipboard();
  await refuseWrites(false);
  await dragAcross(await firstLineOf(pipLine));
  await expectCopied(/refresh timer starts after the token/, "a release copies inside its own event, so a later write refused as WebKit and Firefox refuse one after a long press does not matter", pipLine);
  await allowWrites();

  await resetClipboard();
  await pipLine.click();
  await expectNothingCopied("a plain click copies nothing");

  await resetClipboard();
  await pipField.fill("A draft that stays in the composer");
  await dragAcross(await pipField.boundingBox(), 0.2, 0.8);
  await expectNothingCopied("a selection inside the composer copies nothing");
  await pipField.press("ControlOrMeta+a");
  await pipField.press("ControlOrMeta+c");
  await expect.poll(clipboard, { message: "the keyboard copy keeps working" }).toBe("A draft that stays in the composer");
  await pipField.fill("");

  const ceoFoot = ceo.locator("[data-feature='message-foot']");
  await expect(ceoFoot, "the CEO's finished message ends with one foot").toHaveCount(1);
  await expect(ceoFoot.getByRole("img", { name: "CEO", exact: true })).toBeVisible();
  await expect(pip.locator("[data-feature='message-foot']"), "a turn that still runs has no foot").toHaveCount(0);
  await resetClipboard();
  await ceoFoot.getByRole("button", { name: "Copy", exact: true }).click();
  await expectCopied(/^The workshop is open\.$/, "Copy on a finished message copies its words and says so", ceo.getByText("The workshop is open.", { exact: true }));

  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  const nothing = center.getByText("Decisions wait here", { exact: true });
  await nothing.waitFor();
  await resetClipboard();
  await dragAcross(await firstLineOf(center.locator("header h2")));
  await expectNothingCopied("dragging a tile's title copies nothing");
  await dragAcross(await firstLineOf(nothing));
  await expectCopied(/wait here/, "a card's text is copied", nothing);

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
  await dragAcross(await firstLineOf(code), 0.01, 0.6);
  await expectCopied(/use crate/, "a file's text is copied", code);

  await files.getByRole("button", { name: "Close tile", exact: true }).click();
  await center.getByRole("button", { name: "Close tile", exact: true }).click();
  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Terminal", exact: true }).click();
  const terminal = page.getByRole("region", { name: "Terminal", exact: true });
  await terminal.getByRole("button", { name: "Atlas running", exact: true }).click();
  const rows = terminal.locator(".xterm-rows > div");
  await expect(rows.nth(1)).toContainText("cargo check");
  await resetClipboard();
  await dragAcross(await rows.nth(1).boundingBox(), 0, 0.3);
  await expectCopied(/^\$ cargo ch/, "a terminal's selection is copied", rows.nth(1));

  fixture.chats.find((chat) => chat.id === "pip-chat").turns[0].state = "completed";
  const pipFoot = pip.locator("[data-feature='message-foot']");
  await pipFoot.waitFor();
  await expect(pipFoot.getByRole("img", { name: "Pip", exact: true })).toBeVisible();
  await resetClipboard();
  await pipFoot.getByRole("button", { name: "Copy", exact: true }).click();
  await expectCopied(/^The refresh timer starts after the token has expired\.$/, "a goblin's finished message is copied the same way, not the terminal's selection", pip.getByText("The refresh timer starts after the token has expired.", { exact: true }));

  assert.deepEqual(errors, []);
  console.log(`Copy browser check passed in ${engine} against the fixture controller: releasing a pointer selection copies it from the stream, a card, a file and a terminal, and Copy on a finished message copies its words, with one quiet line that leaves on its own in both themes and with reduced motion, inside the release itself so a later refused write does not matter, and a copy the browser refuses says Not copied; a click, a selection in the composer and a dragged title copy nothing, and the keyboard copy still works.`);
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, `copy-failure-${engine}.png`) });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
