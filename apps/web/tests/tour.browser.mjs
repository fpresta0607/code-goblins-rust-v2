import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const TOUR_STORAGE_KEY = "goblins-tour";
const CARDS = [
  { title: "The CEO", text: "You talk to one CEO. Say what you want, and it decides who does the work.", press: "Open CEO" },
  { title: "Quests", text: "A quest is one piece of work, and it is checked before it lands. Open a quest to see what passed.", press: "Open quests" },
  { title: "Goblins", text: "Each goblin is one agent at work. Open one to watch its session.", press: "Find goblins" },
  { title: "Command Center", text: "When something needs you, it waits in the Command Center as one card.", press: "Open cards" },
  { title: "Away", text: "Turn on Away when you step out. Shift Tab switches between Away and Ask first.", press: "Turn on" },
];

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const pages = [];

function readyFixture() {
  const fixture = createFixtureController();
  fixture.permissions = [];
  fixture.question.answer = { kind: "skip" };
  fixture.agents = { agents: [{ id: "claude-code", name: "Claude Code", version: "2.1.228", state: "ready", reason: null }], available: [] };
  return fixture;
}

async function openPage(fixture) {
  const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
    errors.push(message.text());
  });
  await fixture.install(page);
  pages.push(page);
  return page;
}

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function smallTargets() {
  return [...document.querySelectorAll(".ui button")]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ button, box }) => `${(button.getAttribute("aria-label") ?? button.textContent ?? "").trim().slice(0, 30)} ${Math.round(box.width)}x${Math.round(box.height)}`);
}

const setTheme = (page, theme) =>
  page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);

const settle = (page) =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

async function review(page, name, shown) {
  await page.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    await setTheme(page, theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      const where = `${name} ${theme} ${label}`;
      await page.setViewportSize(viewport);
      await expect(page.getByRole("complementary", { name: "Crew" })).toHaveCount(label === "phone" ? 0 : 1);
      await expect(shown, `${where}: shown`).toBeVisible();
      await shown.scrollIntoViewIfNeeded();
      await settle(page);
      for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${where}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${where}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${where}: every control is on screen`);
      if (label === "phone") assert.deepEqual(await page.evaluate(smallTargets), [], `${where}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme(page, "night");
  await page.setViewportSize(DESKTOP);
  await expect(page.getByRole("complementary", { name: "Crew" })).toHaveCount(1);
}

async function finishFirstRun(page) {
  const tour = page.getByRole("group", { name: "Tour", exact: true });
  await page.goto(origin);
  await page.getByText("First, your agents", { exact: true }).waitFor();
  await expect(tour).toHaveCount(0);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.getByRole("radio", { name: /^Atlas/ }).click();
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.getByRole("radio", { name: "Claude Code", exact: true }).click();
  await expect(tour).toHaveCount(0);
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await page.getByRole("textbox", { name: /^Tell the CEO/ }).waitFor();
  return tour;
}

const storedTour = (page) => page.evaluate((key) => localStorage.getItem(key), TOUR_STORAGE_KEY);

async function expectCard(tour, index) {
  const card = CARDS[index];
  await tour.getByText(card.title, { exact: true }).waitFor();
  await expect(tour.getByText(`${index + 1} of ${CARDS.length}`, { exact: true })).toBeVisible();
  await expect(tour.getByText(card.text, { exact: true })).toBeVisible();
  await expect(tour.getByRole("button", { name: card.press, exact: true })).toBeVisible();
  await expect(tour.getByRole("button", { name: "End tour", exact: true })).toBeVisible();
  await expect(tour.getByRole("button", { name: index === CARDS.length - 1 ? "Done" : "Next", exact: true })).toBeVisible();
  await expect(tour.locator("[data-keycap]")).toHaveCount(0);
}

try {
  const page = await openPage(readyFixture());
  const tour = await finishFirstRun(page);
  const crew = page.getByRole("complementary", { name: "Crew" });
  const ceo = page.getByRole("region", { name: "CEO", exact: true });
  const awayRow = crew.getByRole("button", { name: "Away", exact: true });
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  const questsTile = page.getByRole("region", { name: "Quests", exact: true });
  const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });

  await tour.getByText("A short tour", { exact: true }).waitFor();
  await expect(tour.getByText("The tour shows five ideas, one card each. Help can start it again at any time.", { exact: true })).toBeVisible();
  await expect(heroField).toBeVisible();
  await expect(page.locator("[data-keycap]")).toHaveText(["Send"]);
  assert.equal(await storedTour(page), "offered", "the offer is remembered as soon as it is made");
  await review(page, "tour-offer", tour);
  await tour.getByRole("button", { name: "Start tour", exact: true }).click();

  await expectCard(tour, 0);
  await review(page, "tour-1-ceo", tour);
  await tour.getByRole("button", { name: "Open CEO", exact: true }).click();
  await ceo.getByRole("textbox", { name: "Tell the CEO", exact: true }).waitFor();
  await expect(ceo.getByRole("group", { name: "Tour", exact: true })).toBeVisible();
  await tour.getByRole("button", { name: "Next", exact: true }).click();

  await expectCard(tour, 1);
  await review(page, "tour-2-quests", tour);
  await tour.getByRole("button", { name: "Open quests", exact: true }).click();
  await questsTile.getByRole("group", { name: "Quests", exact: true }).waitFor();
  await expect(ceo.getByRole("group", { name: "Tour", exact: true })).toBeVisible();
  await questsTile.getByRole("button", { name: "Close tile", exact: true }).click();
  await tour.getByRole("button", { name: "Next", exact: true }).click();

  await expectCard(tour, 2);
  await review(page, "tour-3-goblins", tour);
  await tour.getByRole("button", { name: "Find goblins", exact: true }).click();
  await expect(launcher.getByRole("textbox", { name: "Search", exact: true })).toBeFocused();
  await expect(ceo.getByRole("group", { name: "Tour", exact: true })).toBeVisible();
  await launcher.getByRole("button", { name: "Close tile", exact: true }).click();
  await tour.getByRole("button", { name: "Next", exact: true }).click();

  await expectCard(tour, 3);
  await review(page, "tour-4-command-center", tour);
  await tour.getByRole("button", { name: "Open cards", exact: true }).click();
  await commandCenter.getByText("Nothing needs you", { exact: true }).waitFor();
  await expect(ceo.getByRole("group", { name: "Tour", exact: true })).toBeVisible();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await tour.getByRole("button", { name: "Next", exact: true }).click();

  await expectCard(tour, 4);
  await review(page, "tour-5-away", tour);
  await expect(awayRow).toHaveAttribute("aria-pressed", "false");
  await tour.getByRole("button", { name: "Turn on", exact: true }).click();
  await expect(awayRow).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("[data-mode]")).toHaveAttribute("data-mode", "away");
  await expect(tour.getByRole("button", { name: "Turn on", exact: true })).toBeDisabled();
  await awayRow.click();
  await expect(tour.getByRole("button", { name: "Turn on", exact: true })).toBeEnabled();
  await tour.getByRole("button", { name: "Done", exact: true }).click();
  await expect(tour).toHaveCount(0);
  await page.reload();
  await page.getByRole("textbox", { name: /^Tell the CEO/ }).waitFor();
  await expect(tour).toHaveCount(0);

  await page.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("help");
  await launcher.getByRole("button", { name: /^Help/ }).click();
  const help = page.getByRole("region", { name: "Help", exact: true });
  const ideas = page.getByRole("group", { name: "Ideas", exact: true });
  const ideaNames = (await help.getByRole("group", { name: "Ideas", exact: true }).locator("span.font-semibold").allTextContents()).map((name) => name.trim());
  assert.deepEqual(ideaNames, ["Start tour", ...CARDS.map((card) => card.title)], "Help lists the tour, then the five ideas in the tour's order");
  await review(page, "help", ideas);

  await help.getByRole("button", { name: /^Command Center/ }).click();
  await commandCenter.getByText("Nothing needs you", { exact: true }).waitFor();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await help.getByRole("button", { name: /^Goblins/ }).click();
  await expect(launcher.getByRole("textbox", { name: "Search", exact: true })).toBeFocused();
  await launcher.getByRole("button", { name: "Close tile", exact: true }).click();
  await help.getByRole("button", { name: /^Away/ }).click();
  await expect(awayRow).toHaveAttribute("aria-pressed", "true");
  await awayRow.click();
  await help.getByRole("button", { name: /^Quests/ }).click();
  await questsTile.getByRole("group", { name: "Quests", exact: true }).waitFor();
  await questsTile.getByRole("button", { name: "Close tile", exact: true }).click();
  await help.getByRole("button", { name: /^The CEO/ }).click();
  await expect(ceo).toBeVisible();

  await help.getByRole("button", { name: /^Start tour/ }).click();
  await expectCard(tour, 0);
  await tour.getByRole("button", { name: "Next", exact: true }).click();
  await expectCard(tour, 1);
  await tour.getByRole("button", { name: "Next", exact: true }).click();
  await expectCard(tour, 2);
  await tour.getByRole("button", { name: "End tour", exact: true }).click();
  await expect(tour).toHaveCount(0);
  await expect(help).toBeVisible();
  await page.reload();
  await help.getByRole("button", { name: /^Start tour/ }).waitFor();
  await expect(tour).toHaveCount(0);
  assert.equal(await storedTour(page), "offered");

  const untouched = await openPage(readyFixture());
  const untouchedTour = await finishFirstRun(untouched);
  await untouchedTour.getByText("A short tour", { exact: true }).waitFor();
  await untouched.reload();
  await untouched.getByRole("textbox", { name: /^Tell the CEO/ }).waitFor();
  await expect(untouchedTour).toHaveCount(0);

  const declining = await openPage(readyFixture());
  await declining.goto(origin);
  await declining.getByText("First, your agents", { exact: true }).waitFor();
  await declining.getByRole("button", { name: "New tile", exact: true }).click();
  await declining.getByRole("textbox", { name: "Search", exact: true }).fill("help");
  await declining.getByRole("button", { name: /^Help/ }).click();
  const helpWithoutCeo = declining.getByRole("region", { name: "Help", exact: true });
  await helpWithoutCeo.getByRole("button", { name: /^The CEO/ }).waitFor();
  await expect(helpWithoutCeo.getByRole("button", { name: /^Start tour/ })).toHaveCount(0);
  await helpWithoutCeo.getByRole("button", { name: "Close tile", exact: true }).click();
  const decliningTour = await finishFirstRun(declining);
  await decliningTour.getByRole("button", { name: "Not now", exact: true }).click();
  await expect(decliningTour).toHaveCount(0);
  await declining.reload();
  await declining.getByRole("textbox", { name: /^Tell the CEO/ }).waitFor();
  await expect(decliningTour).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    "Tour browser check passed against the fixture controller: offered once at the end of the first run, five cards each opening the real control, started from Help, left on a middle card, never back after a reload, both themes at desktop and phone width.",
  );
} catch (error) {
  for (const [index, page] of pages.entries()) {
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `tour-failure-${index}.png`) });
    }
  }
  console.error(await pages.at(-1)?.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
