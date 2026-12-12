import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { fixtureFor } from "./feature-driver.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const SHORT_PHONE = { width: 390, height: 560 };
const SHORT_DESKTOP = { width: 1280, height: 560 };
const TOUR_STORAGE_KEY = "goblins-tour";
const CARDS = [
  { title: "The CEO", text: "You talk to one CEO. Say what you want, and it decides who does the work.", press: "Ask CEO" },
  { title: "Quests", text: "A quest is one piece of work, and it is checked before it lands. Open a quest to see what passed.", press: "Open quests" },
  { title: "Goblins", text: "Each goblin is one agent at work. Open one to watch its session.", press: "Find goblins" },
  { title: "Command Center", text: "When something needs you, it waits in the Command Center as one card.", press: "Open cards" },
  { title: "Away", text: "Turn on Away when you step out, and the CEO decides what it may without asking you. When you turn it off, its report lists each decision, and you can change any of them.", press: "Turn on" },
];

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const pages = [];

function readyFixture() {
  const fixture = createFixtureController();
  fixture.permissions = [];
  fixture.question.answer = { kind: "skip" };
  fixture.agents = { agents: [{ id: "claude-code", name: "Claude Code", version: "2.1.228", state: "ready", reason: null, sign_in: null }], available: [] };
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

function scrollStreamToTop() {
  const scroller = [...document.querySelectorAll('[data-feature="ceo"] *')].find((element) => getComputedStyle(element).overflowY === "auto" && element.scrollHeight > element.clientHeight);
  if (!scroller) return false;
  scroller.scrollTop = 0;
  scroller.dispatchEvent(new Event("scroll"));
  return true;
}

const setTheme = (page, theme) =>
  page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);

const settle = async (page) => {
  await page.waitForFunction(() => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim())));
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await page.waitForFunction(() => [...document.images].every((image) => image.complete));
};

async function review(page, name, shown) {
  await page.mouse.move(0, 0);
  for (const theme of ["night", "light"]) {
    await setTheme(page, theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      const where = `${name} ${theme} ${label}`;
      await page.setViewportSize(viewport);
      await expect(page.locator('[data-feature="crew-sidebar"]')).toHaveCount(label === "phone" ? 0 : 1);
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
  await expect(page.locator('[data-feature="crew-sidebar"]')).toHaveCount(1);
}

async function finishFirstRun(page) {
  const tour = page.getByRole("dialog", { name: "Tour", exact: true });
  await page.goto(origin);
  await page.getByText("First, your agents", { exact: true }).waitFor();
  await expect(tour).toHaveCount(0);
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.getByRole("radio", { name: /^Atlas/ }).click();
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.getByRole("radio", { name: "Claude Code", exact: true }).click();
  await expect(tour).toHaveCount(0);
  await page.getByRole("button", { name: "Start", exact: true }).click();
  await expectCard(tour, 0);
  return tour;
}

const closeReport = (page) => page.getByRole("dialog", { name: "While you were away", exact: true }).getByRole("button", { name: "Close", exact: true }).click();
const storedTour = (page) => page.evaluate((key) => localStorage.getItem(key), TOUR_STORAGE_KEY);
async function expectSpotlight(page, target) {
  const spot = page.locator("[data-spotlight]");
  const card = page.locator("[data-tour-card]");
  await expect(card).toBeInViewport({ ratio: 1 });
  await expect.poll(async () => {
    const [hole, control, panel] = await Promise.all([spot.boundingBox(), target.boundingBox(), card.boundingBox()]);
    return hole && control && panel && Math.abs(hole.x - control.x) < 1 && Math.abs(hole.y - control.y) < 1 &&
      Math.abs(hole.width - control.width) < 1 && Math.abs(hole.height - control.height) < 1 &&
      (hole.x >= panel.x + panel.width || hole.y >= panel.y + panel.height || hole.x + hole.width <= panel.x || hole.y + hole.height <= panel.y);
  }).toBe(true);
  await expect(spot).not.toHaveCSS("box-shadow", "none");
  assert.ok(await card.evaluate((node) => node.contains(document.activeElement)));
}

async function expectCard(tour, index) {
  const card = CARDS[index];
  await tour.getByText(card.title, { exact: true }).waitFor();
  await expect(tour.getByText(`${index + 1} of ${CARDS.length}`, { exact: true })).toBeVisible();
  await expect(tour.getByText(card.text, { exact: true })).toBeVisible();
  await expect(tour.getByRole("button", { name: "End tour", exact: true })).toBeVisible();
  await expect(tour.getByRole("button", { name: index === CARDS.length - 1 ? "Done" : "Next", exact: true })).toBeVisible();
  await expect(tour.getByRole("button", { name: card.press, exact: true })).toBeVisible();
  await expect(tour.locator("[data-keycap]")).toHaveCount(0);
}

try {
  const page = await openPage(readyFixture());
  const tour = await finishFirstRun(page);
  const crew = page.locator('[data-feature="crew-sidebar"]');
  const ceo = page.getByRole("region", { name: "CEO", exact: true });
  const awayRow = crew.getByRole("button", { name: "Away", exact: true });
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  const questsTile = page.getByRole("region", { name: "Quests", exact: true });
  const wayOn = (name) => tour.getByRole("button", { name, exact: true });
  const dockField = ceo.getByRole("textbox", { name: /^Tell the CEO/ });
  await expect(page.locator('[data-feature="ceo"]')).toHaveCount(0);
  assert.equal(await storedTour(page), "offered");
  await expect(wayOn("Next")).toBeFocused();
  await expect(wayOn("Back")).toBeDisabled();
  await page.keyboard.press("Enter");
  await expectCard(tour, 1);
  await wayOn("Back").press("Enter");
  await expectCard(tour, 0);
  const targets = ["[data-mode]", '[data-feature="sidebar-new-quest"]', '[data-feature="sidebar-search"]', '[data-feature="sidebar-command-center"]', '[data-feature="sidebar-away"]'];
  for (const [index, target] of targets.entries()) {
    await expectCard(tour, index);
    await expectSpotlight(page, page.locator(target).first());
    await review(page, "tour-" + index, tour);
    if (index < CARDS.length - 1) await wayOn("Next").press("Enter");
  }
  await wayOn("Turn on").click();
  await expect(tour.getByRole("status")).toHaveText("Away is on");
  await wayOn("Done").click();
  await expect(tour).toHaveCount(0);
  await expect(dockField).toBeFocused();
  await expect(awayRow).toHaveAttribute("aria-pressed", "true");
  await awayRow.click();
  await closeReport(page);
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
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await help.getByRole("button", { name: /^Goblins/ }).click();
  await expect(launcher.getByRole("textbox", { name: "Search", exact: true })).toBeFocused();
  await launcher.getByRole("button", { name: "Close tile", exact: true }).click();
  await help.getByRole("button", { name: /^Away/ }).click();
  await expect(awayRow).toHaveAttribute("aria-pressed", "true");
  await awayRow.click();
  await closeReport(page);
  await help.getByRole("button", { name: /^Quests/ }).click();
  await questsTile.getByText("Quests appear here", { exact: true }).waitFor();
  await questsTile.getByRole("button", { name: "Close tile", exact: true }).click();
  await help.getByRole("button", { name: /^The CEO/ }).click();
  await expect(ceo).toBeVisible();

  await dockField.fill("What should we build first?");
  await dockField.press("Enter");
  await expect(ceo.getByText("The controller and web workspace are connected.", { exact: true })).toHaveCount(2);
  assert.ok(await page.evaluate(scrollStreamToTop), "the CEO's conversation is long enough to scroll");
  await expect(dockField).toBeVisible();
  await help.getByRole("button", { name: /^Start tour/ }).click();
  await expectCard(tour, 0);
  await expect(tour).toBeInViewport({ ratio: 1 });
  await wayOn("Next").dblclick();
  await expectCard(tour, 1);
  await wayOn("Next").click();
  await expectCard(tour, 2);
  await tour.getByRole("button", { name: "End tour", exact: true }).click();
  await expect(tour).toHaveCount(0);
  await expect(help.getByRole("button", { name: /^Start tour/ })).toBeFocused();
  await expect(help).toBeVisible();
  await page.reload();
  await help.getByRole("button", { name: /^Start tour/ }).waitFor();
  await expect(tour).toHaveCount(0);
  assert.equal(await storedTour(page), "offered");

  await page.setViewportSize(PHONE);
  await expect(crew).toHaveCount(0);
  await page.getByRole("button", { name: "New tile", exact: true }).click();
  await page.getByRole("textbox", { name: "Search", exact: true }).fill("help");
  await page.getByRole("button", { name: /^Help/ }).click();
  await page.getByRole("button", { name: /^Start tour/ }).click();
  await expectCard(tour, 0);
  await expect(tour).toBeInViewport({ ratio: 1 });
  for (const index of [1, 2, 3]) {
    await wayOn("Next").click();
    await expectCard(tour, index);
  }
  await tour.getByRole("button", { name: "Open cards", exact: true }).click();
  await page.getByText("Decisions wait here", { exact: true }).waitFor();
  await expect(tour).toHaveCount(0);
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(tour).toHaveCount(0);
  await expect(dockField).toBeVisible();
  await page.setViewportSize(DESKTOP);

  const live = await openPage(fixtureFor("crew"));
  await live.emulateMedia({ reducedMotion: "reduce" });
  await live.goto(origin);
  await live.getByRole("button", { name: "New tile", exact: true }).click();
  await live.getByRole("textbox", { name: "Search", exact: true }).fill("help");
  await live.getByRole("button", { name: /^Help/ }).click();
  const restart = live.getByRole("button", { name: /^Start tour/ });
  const layer = live.getByRole("dialog", { name: "Tour" });
  const next = layer.getByRole("button", { name: "Next", exact: true });
  await restart.click();
  await expectSpotlight(live, live.locator('[data-feature="composer"] [data-mode]'));
  await next.press("Tab");
  await expect(layer.getByRole("button", { name: "Ask CEO" })).toBeFocused();
  await live.keyboard.press("Shift+Tab");
  await expect(next).toBeFocused();
  await next.press("Enter");
  await expectSpotlight(live, live.locator("[data-tour-quest]").first());
  await next.press("Enter");
  await expectSpotlight(live, live.locator('[data-feature="sidebar-goblin"]').first());
  assert.equal(await layer.evaluate((node) => node.getAnimations({ subtree: true }).length), 0);
  await live.keyboard.press("Escape");
  await expect(restart).toBeFocused();
  await restart.click();
  await next.click();
  await next.click();
  await layer.getByRole("button", { name: "Find goblins" }).click();
  await expect(live.getByRole("textbox", { name: "Message Pip" })).toBeVisible();
  await expect(layer).toHaveCount(0);

  const untouched = await openPage(readyFixture());
  const untouchedTour = await finishFirstRun(untouched);
  for (const viewport of [SHORT_PHONE, SHORT_DESKTOP]) {
    await untouched.setViewportSize(viewport);
    await expect(untouched.locator('[data-feature="crew-sidebar"]')).toHaveCount(viewport === SHORT_PHONE ? 0 : 1);
    await expect(untouchedTour).toBeVisible();
    await expectSpotlight(untouched, untouched.locator("[data-mode]"));
  }
  await untouched.setViewportSize(DESKTOP);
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
  await declining.keyboard.press("Escape");
  await expect(decliningTour).toHaveCount(0);
  await expect(declining.getByRole("textbox", { name: "Tell the CEO what to build", exact: true })).toBeFocused();
  await declining.reload();
  await declining.getByRole("textbox", { name: /^Tell the CEO/ }).waitFor();
  await expect(decliningTour).toHaveCount(0);

  const refusing = await openPage(readyFixture());
  await refusing.addInitScript(() => {
    Storage.prototype.setItem = () => {
      throw new DOMException("The quota has been exceeded.", "QuotaExceededError");
    };
  });
  const refusingTour = await finishFirstRun(refusing);
  await expectCard(refusingTour, 0);
  assert.equal(await storedTour(refusing), null, "a refused write is simply not remembered");

  assert.deepEqual(errors, []);
  console.log(
    "Tour browser check passed against the fixture controller: offered once at the end of the first run, five cards each opening the real control, started from Help into view, left on a middle card, never back after a reload, focus kept, double presses harmless, short screens and refused storage, both themes at desktop and phone width.",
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
