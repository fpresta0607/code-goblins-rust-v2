import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin, RUN_SESSION, runCard } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const MARKUP = `<img src=x onerror="document.title='owned'">`;
const CARDS_NOT_UNDERSTOOD = "The controller returned cards this screen does not understand.";

function stubNotifications() {
  window.testNotifications = [];
  Document.prototype.hasFocus = () => false;
  window.Notification = class {
    static permission = "granted";
    constructor(title, options) {
      window.testNotifications.push({ title, body: options.body });
    }
    close() {}
  };
}

const fixture = fixtureFor("waiting-run");
const { requests } = fixture;
fixture.sessions.push({ ...fixture.sessions[0], id: RUN_SESSION, address: `terminal-${RUN_SESSION}`, created_at_ms: 1, updated_at_ms: 1 });
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: "UTC" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error") return;
  const { url } = message.location();
  if (isUnservedRoute(url) || fixture.failedOnPurpose.has(url)) return;
  errors.push(message.text());
});
await page.addInitScript(stubNotifications);
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const commandCenter = page.locator('[data-feature="command-center"]');
const card = commandCenter.locator('[data-feature="run-card"]');
const terminals = page.locator('[data-feature="terminal"]');
const cardButton = (name) => card.getByRole("button", { name, exact: true });
const writes = () => requests.filter((request) => request.path.startsWith("/v2/cards/"));
const cardsOf = () => fixture.ownerCards.cards;
const setCard = (id, parts) => {
  const index = cardsOf().findIndex((candidate) => candidate.id === id);
  cardsOf()[index] = { ...cardsOf()[index], ...parts };
};
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
const smallTargets = (selector) =>
  page.evaluate(
    (scope) =>
      [...document.querySelectorAll(`${scope} button`)]
        .map((button) => ({ button, box: button.getBoundingClientRect() }))
        .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
        .map(({ button, box }) => `${button.getAttribute("aria-label") ?? button.textContent}:${Math.round(box.width)}x${Math.round(box.height)}`),
    selector,
  );
const checkDesign = async (label, width, scope) => {
  await page.mouse.move(0, 0);
  await settle();
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  if (width === "phone") assert.deepEqual(await smallTargets(scope), [], `${label}: touch targets are 44px`);
};
const openCommandCenter = async () => {
  if ((await commandCenter.count()) > 0) return;
  if ((await crew.count()) === 0) await page.getByRole("button", { name: /^Command Center/ }).first().click();
  else await crew.getByRole("button", { name: /^Command Center/ }).click();
  await commandCenter.waitFor();
};
const closeCommandCenter = async () => {
  if ((await commandCenter.count()) === 0) return;
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).first().click();
  await expect(commandCenter).toHaveCount(0);
};
const review = async (name, shown) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await openCommandCenter();
      await shown.first().waitFor();
      await shown.first().scrollIntoViewIfNeeded();
      await checkDesign(`${name} ${theme} ${width}`, width, '[data-feature="command-center"]');
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`), fullPage: true });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
};
const tokens = () => card.getByRole("list", { name: "Command" }).locator("li > bdi").allTextContents();

try {
  const goblinCard = runCard("run-sign-in", {
    argv: ["gh", "auth", "login", MARKUP],
    needs_typing: true,
    asked_by: { role: "goblin", chat_id: "pip-chat" },
    why: "Open the pull request",
    changes: "Signs GitHub in for you",
    created_at_ms: Date.now() - 30_000,
  });
  cardsOf().push(goblinCard);
  await page.goto(origin);

  await expect(page).toHaveTitle("(2) Goblins");
  await expect(page.locator('[data-feature="alert"]')).toContainText("CEO");
  await expect
    .poll(() => page.evaluate(() => window.testNotifications), { message: "each command raises one notification titled by its project" })
    .toEqual([
      { title: "Atlas", body: "Asks to run a command" },
      { title: "Atlas", body: "Asks to run a command" },
    ]);
  await crew.getByRole("button", { name: /^CEO/ }).click();
  await expect(page.getByRole("region", { name: "CEO", exact: true }).getByText("2 cards wait in the Command Center", { exact: true })).toHaveCount(1);

  await openCommandCenter();
  await card.waitFor();
  assert.deepEqual(await tokens(), ["npm", "run", "build"]);
  await expect(card).toContainText("Check the site builds");
  await expect(card).toContainText("Writes the dist folder");
  await expect(card).toContainText("/projects/atlas");
  await expect(card).toContainText("Stops at 10 min or 1 MB of output");
  await expect(card.getByText("1 of 2")).toBeVisible();
  await review("run-card-waiting", card);

  await card.getByRole("button", { name: "Next card", exact: true }).click();
  assert.deepEqual(await tokens(), ["gh", "auth", "login", MARKUP]);
  assert.equal(await card.getByRole("list", { name: "Command" }).locator("img").count(), 0);
  assert.notEqual(await page.title(), "owned");
  await expect(card).not.toContainText("Stops at");
  await card.getByRole("button", { name: "Previous card", exact: true }).click();
  assert.deepEqual(await tokens(), ["npm", "run", "build"]);

  await cardButton("Run").focus();
  await page.keyboard.press("Enter");
  await expect(card).toContainText("Running");
  await expect(card.getByRole("list", { name: "Last lines" })).toContainText("compiling 12 files");
  const [press] = writes();
  assert.equal(press.path, "/v2/cards/run-build/run");
  assert.equal(press.body.digest, cardsOf()[0].digest);
  assert.match(press.body.client, /^window-[0-9a-f-]{36}$/);
  await expect(page).toHaveTitle("(1) Goblins");
  await expect(cardButton("Run")).toHaveCount(0);
  await review("run-card-running", card);

  setCard("run-build", { state: "ended", end: { how: "exited", code: 2 }, lines: ["compiling 12 files", "error: missing module"] });
  await expect(card).toContainText("Failed with exit 2");
  await expect(page).toHaveTitle("(2) Goblins");
  await cardButton("Done").click();
  await expect.poll(() => writes().at(-1)?.path).toBe("/v2/cards/run-build/done");
  await expect(page).toHaveTitle("(1) Goblins");

  await card.waitFor();
  assert.deepEqual(await tokens(), ["gh", "auth", "login", MARKUP]);
  await cardButton("Run").click();
  await terminals.first().waitFor();
  await expect(card).toContainText("Running in a terminal");
  setCard("run-sign-in", { state: "ended", end: { how: "exited", code: 0 } });
  await expect(terminals).toHaveCount(0);
  await expect(card).toContainText("Ended cleanly");
  await expect(page).toHaveTitle("Goblins");

  cardsOf().push(runCard("run-deploy", { argv: ["make", "deploy"], needs_typing: true, created_at_ms: Date.now() }));
  await expect(page).toHaveTitle("(1) Goblins");
  await closeCommandCenter();
  await openCommandCenter();
  await card.waitFor();
  assert.deepEqual(await tokens(), ["make", "deploy"]);
  await cardButton("Run").click();
  await terminals.first().waitFor();
  setCard("run-deploy", { state: "ended", end: { how: "exited", code: 1 } });
  await expect(card).toContainText("Failed with exit 1");
  await expect(terminals).toHaveCount(1);
  await cardButton("Done").click();
  await expect(page).toHaveTitle("Goblins");

  cardsOf().push(runCard("run-migrate", { argv: ["npm", "run", "migrate"], created_at_ms: Date.now() }));
  await expect(page).toHaveTitle("(1) Goblins");
  await card.waitFor();
  await card.getByRole("textbox", { name: "Note", exact: true }).fill("Use the staging database");
  await cardButton("Decline").click();
  await expect(card).toContainText("Declined");
  await expect(card).toContainText("Use the staging database");
  assert.deepEqual(writes().at(-1).body, { digest: cardsOf().at(-1).digest, note: "Use the staging database" });
  await expect(page).toHaveTitle("Goblins");

  await page.emulateMedia({ reducedMotion: "reduce" });
  cardsOf().push(runCard("run-lint", { argv: ["npm", "run", "lint"], created_at_ms: Date.now() }));
  await expect(page).toHaveTitle("(1) Goblins");
  await closeCommandCenter();
  await openCommandCenter();
  await expect(card.getByRole("list", { name: "Command" })).toContainText("lint");
  await expect(cardButton("Run")).toHaveCSS("transition-duration", "0s");
  await page.emulateMedia({ reducedMotion: null });

  cardsOf().push({ ...runCard("run-bad"), approved: true });
  await expect(commandCenter.getByText(CARDS_NOT_UNDERSTOOD)).toBeVisible();
  cardsOf().pop();
  await expect(commandCenter.getByText(CARDS_NOT_UNDERSTOOD)).toHaveCount(0);

  const plain = fixtureFor("ready");
  const before = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: "UTC" });
  const beforeErrors = [];
  before.on("pageerror", (error) => beforeErrors.push(error.message));
  before.on("console", (message) => {
    if (message.type() === "error" && !isUnservedRoute(message.location().url)) beforeErrors.push(message.text());
  });
  await plain.install(before);
  await before.goto(origin);
  await before.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Command Center/ }).click();
  await expect(before.locator('[data-feature="command-center"]')).toContainText("Nothing needs you");
  await expect(before).toHaveTitle("Goblins");
  assert.deepEqual(beforeErrors, []);
  await before.close();

  assert.deepEqual(errors, []);
  console.log("Owner cards browser check passed: a command waits, runs once on the owner's press, streams its lines, closes its terminal on a clean end, keeps it on a failure, and is declined with a note.");
} catch (error) {
  if (output) await page.screenshot({ path: path.join(output, "owner-cards-failure.png"), fullPage: true }).catch(() => {});
  console.error(await page.locator("body").innerText().catch(() => ""));
  throw error;
} finally {
  await browser.close();
}
