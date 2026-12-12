import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import packageJson from "../package.json" with { type: "json" };
import { SEEN_VERSION_KEY } from "../src/shell/whats-new-model.ts";
import { WHATS_NEW } from "../src/ui/help/help-content.ts";
import { notePages, releaseDate } from "../src/ui/help/release-note.ts";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, openSettingsSection, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const [NEWEST] = WHATS_NEW;
const { changes, next } = NEWEST;
const pages = notePages(NEWEST);
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const opened = [];

async function openApp(state, seenVersion) {
  const served = fixtureFor(state);
  served.whatsNewSeen = null;
  const context = await browser.newContext({
    viewport: VIEWPORTS.desktop,
    serviceWorkers: "block",
    storageState: { cookies: [], origins: seenVersion === null ? [] : [{ origin, localStorage: [{ name: SEEN_VERSION_KEY, value: seenVersion }] }] },
  });
  const page = await context.newPage();
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    const { url } = message.location();
    if (message.type() === "error" && !isUnservedRoute(url) && !served.failedOnPurpose.has(url)) errors.push(message.text());
  });
  await served.install(page);
  await page.goto(origin);
  await page.getByRole("complementary", { name: "Crew" }).waitFor();
  opened.push(page);
  return { page, served, note: page.getByRole("dialog", { name: "What's new", exact: true }) };
}

const nextPolls = async (page) => {
  for (let poll = 0; poll < 2; poll += 1) await page.waitForResponse((response) => new URL(response.url()).pathname === "/v2/questions");
};

const setTheme = async (page, theme) => {
  await page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
  await page.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {}))));
};

function smallTargets() {
  return [...document.querySelectorAll("dialog[open] button")]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ button, box }) => `${button.getAttribute("aria-label") ?? button.textContent} ${Math.round(box.width)}x${Math.round(box.height)}`);
}

async function pictureNote(page, note, name) {
  await page.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    for (const width of ["desktop", "phone"]) {
      const where = `${name} ${theme} ${width}`;
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(page.getByRole("complementary", { name: "Crew" }), where).toHaveCount(width === "phone" ? 0 : 1);
      await setTheme(page, theme);
      await expect(note, where).toBeVisible();
      for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${where}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: no sideways scroll`);
      if (width === "phone") assert.deepEqual(await page.evaluate(smallTargets), [], `${where}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`) });
      }
    }
  }
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(page.getByRole("complementary", { name: "Crew" })).toHaveCount(1);
  await setTheme(page, "night");
}

try {
  assert.equal(NEWEST.version, packageJson.version, "the newest note is for the running version");
  assert.ok(next.length > 0, "the running version's note says what comes next");

  const first = await openApp("ready", null);
  const { page, note } = first;
  const press = (name) => note.getByRole("button", { name, exact: true });
  const showsChange = async (at, label) => {
    await expect(note.getByRole("heading", { level: 3 }), label).toHaveText(changes[at].title);
    await expect(note.getByText(changes[at].line, { exact: true }), label).toBeVisible();
    await expect(note.getByText(`${at + 1} of ${pages}`, { exact: true }), label).toBeVisible();
  };
  const showsNext = async (label) => {
    await expect(note.getByRole("heading", { level: 3 }), label).toHaveText("Coming next");
    await expect(note.getByRole("list", { name: "Coming next" }).getByRole("listitem"), label).toHaveText([...next]);
    await expect(note.getByText(`${pages} of ${pages}`, { exact: true }), label).toBeVisible();
  };

  await expect(note, "on the first launch of a version the note opens by itself").toBeVisible();
  await expect(note.getByText(`Goblins ${NEWEST.version}, ${releaseDate(NEWEST.date)}`, { exact: true })).toBeVisible();
  await showsChange(0, "the first change comes first");
  await expect(note.getByRole("heading", { level: 3 }), "one change at a time").toHaveCount(1);
  assert.ok(await note.evaluate((panel) => panel.contains(document.activeElement)), "the note takes focus when it opens");
  assert.equal(await page.evaluate((key) => localStorage.getItem(key), SEEN_VERSION_KEY), packageJson.version, "the version is remembered once its note is shown");
  await pictureNote(page, note, "whats-new-first");

  await page.keyboard.press("ArrowRight");
  await showsChange(1, "Right moves to the next change");
  await page.keyboard.press("ArrowLeft");
  await showsChange(0, "Left moves back");
  await page.keyboard.press("3");
  await showsChange(2, "a number goes to that change");
  await press("Next").click();
  await showsChange(3, "Next moves on");
  await press("Previous card").click();
  await showsChange(2, "the pager moves back");
  await press("Next card").click();
  await showsChange(3, "the pager moves on");
  for (let at = 3; at < changes.length; at += 1) await press("Next").click();
  await showsNext("after the last change comes what is next");
  await expect(press("Done"), "the last page closes with one action, where Next was").toBeFocused();
  await page.keyboard.press("ArrowRight");
  await showsNext("Right stays on the last page");
  await expect(press("Next")).toHaveCount(0);
  await expect(press("Close"), "Close is there on every page").toBeVisible();
  await pictureNote(page, note, "whats-new-next");
  await press("Done").click();
  await expect(note).toHaveCount(0);

  await page.reload();
  await page.getByRole("complementary", { name: "Crew" }).waitFor();
  await nextPolls(page);
  await expect(note, "a reload leaves the note closed").toHaveCount(0);

  const crew = page.getByRole("complementary", { name: "Crew" });
  const settingsButton = crew.getByRole("button", { name: "Settings", exact: true });
  await settingsButton.click();
  await openSettingsSection(page.getByRole("region", { name: "Settings", exact: true }), "About");
  const again = page.getByRole("region", { name: "Settings", exact: true }).getByRole("button", { name: /^What's new/ });
  await expect(again).toHaveText(`What's newGoblins ${NEWEST.version}`);
  await again.click();
  await showsChange(0, "Settings opens the note again from its first change");
  await page.keyboard.press("2");
  await showsChange(1, "a number moves there");
  await page.keyboard.press("Escape");
  await expect(note, "Escape closes the note").toHaveCount(0);
  await expect(again, "focus returns to where the note was opened").toBeFocused();
  await again.press("Enter");
  await showsChange(0, "the keyboard opens it again, from the start");
  await press("Close").click();
  await expect(note, "Close closes from any page").toHaveCount(0);

  const updated = await openApp("ready", "2.0.0-0");
  await expect(updated.note, "after an update the new version's note opens by itself").toBeVisible();

  const waiting = await openApp("waiting-question", null);
  await expect(waiting.page.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  await nextPolls(waiting.page);
  await expect(waiting.note, "the note never opens while a card waits for the owner").toHaveCount(0);
  assert.equal(await waiting.page.evaluate((key) => localStorage.getItem(key), SEEN_VERSION_KEY), null, "a held note is not marked seen");
  const waitingCrew = waiting.page.getByRole("complementary", { name: "Crew" });
  await waitingCrew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click();
  const selected = waiting.page.locator('[data-feature="question-card"] [role="radio"][aria-checked="true"]');
  await expect(selected).toContainText("Run checks");
  await waitingCrew.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = waiting.page.getByRole("region", { name: "Settings", exact: true });
  await openSettingsSection(settings, "About");
  await settings.getByRole("button", { name: /^What's new/ }).click();
  await expect(waiting.note).toBeVisible();
  await waiting.page.evaluate(() => document.activeElement.blur());
  await waiting.page.keyboard.press("2");
  await expect(selected).toContainText("Run checks");
  await waiting.page.keyboard.press("Escape");
  await expect(waiting.note).toHaveCount(0);
  waiting.served.question.answer = { kind: "skip" };
  await expect(waiting.note, "once nothing waits the note opens").toBeVisible();

  const firstRun = await openApp("first-run", null);
  await expect(firstRun.page.getByText("First, your agents", { exact: true })).toBeVisible();
  await nextPolls(firstRun.page);
  await expect(firstRun.note, "the note waits until the first run is done").toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    "What's New browser check passed against the fixture controller: the newest note opens by itself the first time the app opens on its version, with its date, one change at a time and then what comes next, paged by the card pager, arrows and number keys, in both themes at desktop and phone width; a reload leaves it closed, Settings opens it again, Escape and Close close it and focus returns; an update opens the new note; it never opens while a card waits or during the first run, and opens once the card is answered.",
  );
} catch (error) {
  for (const [at, page] of opened.entries()) {
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `whats-new-failure-${at}.png`) });
    }
  }
  if (opened[0]) console.error(await opened[0].locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
