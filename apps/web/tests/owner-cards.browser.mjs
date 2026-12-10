import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { SIGN_IN_LINK, SIGN_IN_REASON } from "./feature-driver.mjs";
import { elicitationCard, isUnservedRoute, keyCard, origin, RUN_SESSION, runCard, signInCard } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const MARKUP = `<img src=x onerror="document.title='owned'">`;
const CARDS_NOT_UNDERSTOOD = "The controller returned cards this screen does not understand.";
const DEVICE_ADDRESS = "https://login.example.com/device?user=1";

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
  if ((await crew.count()) === 0) await page.getByRole("button", { name: /^Command Center/ }).first().click();
  else if ((await commandCenter.count()) === 0) await crew.getByRole("button", { name: /^Command Center/ }).click();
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
let shownPage = page;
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
  const words = card.locator('[data-speaker="CEO"]');
  await expect(words).toContainText("Check the site builds");
  await expect(words).toContainText("Writes the dist folder");
  await expect(card).toContainText("/projects/atlas");
  await expect(card).toContainText("/usr/bin/npm");
  await expect(card).toContainText("Files this command reads are not checked");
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

  const sendOutput = card.getByRole("checkbox", { name: "Send output", exact: true });
  await expect(sendOutput).not.toBeChecked();
  await sendOutput.click();
  await expect(sendOutput).toBeChecked();
  await cardButton("Run").focus();
  await page.keyboard.press("Enter");
  await expect(card).toContainText("Running");
  await expect(card.getByRole("list", { name: "Last lines" })).toContainText("compiling 12 files");
  const [press] = writes();
  assert.equal(press.path, "/v2/cards/run-build/run");
  assert.equal(press.body.digest, cardsOf()[0].digest);
  assert.match(press.body.client, /^window-[0-9a-f-]{36}$/);
  assert.equal(press.body.send_output, true);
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
  await expect(sendOutput).toHaveCount(0);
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

  cardsOf().push(runCard("run-bad", { why: `Check${String.fromCharCode(0x2065)} the build`, created_at_ms: Date.now() }));
  const unreadable = commandCenter.locator('[data-feature="unreadable-card"]');
  await expect(commandCenter.getByRole("button", { name: "Next card", exact: true })).toBeEnabled();
  for (let step = 0; step < cardsOf().length && (await unreadable.count()) === 0; step += 1) await commandCenter.getByRole("button", { name: "Next card", exact: true }).click();
  await expect(unreadable).toContainText("This card cannot be shown");
  await review("unreadable-card", unreadable);
  await unreadable.getByRole("button", { name: "Decline", exact: true }).click();
  await expect(unreadable).toHaveCount(0);
  assert.deepEqual(writes().at(-1), { ...writes().at(-1), path: "/v2/cards/run-bad/decline", body: { digest: runCard("run-bad").digest } });

  cardsOf().push(runCard("run-twice"), runCard("run-twice"));
  await expect(commandCenter.getByText(CARDS_NOT_UNDERSTOOD)).toBeVisible();
  cardsOf().splice(-2);
  await expect(commandCenter.getByText(CARDS_NOT_UNDERSTOOD)).toHaveCount(0);

  const signing = fixtureFor("waiting-sign-in");
  signing.ownerCards.cards.push(signInCard("gemini", "Gemini CLI"), signInCard("lantern", "Lantern"), signInCard("pi", "Pi"));
  signing.signInLinks.set("lantern", { url: SIGN_IN_LINK, at_ms: Date.now() });
  const signPage = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: "UTC" });
  signPage.on("pageerror", (error) => errors.push(error.message));
  signPage.on("console", (message) => {
    if (message.type() !== "error") return;
    const { url } = message.location();
    if (isUnservedRoute(url) || signing.failedOnPurpose.has(url)) return;
    errors.push(message.text());
  });
  await signPage.addInitScript(stubNotifications);
  await signing.install(signPage);
  shownPage = signPage;
  let releaseLantern = () => {};
  const lanternHeld = new Promise((resolve) => {
    releaseLantern = resolve;
  });
  await signPage.route(`${origin}/v2/agents/lantern/sign-in`, async (route) => {
    await lanternHeld;
    await route.fallback();
  });
  const signCenter = signPage.locator('[data-feature="command-center"]');
  const signCard = signCenter.locator('[data-feature="sign-in-card"]');
  const signCrew = signPage.getByRole("complementary", { name: "Crew" });
  const signedIn = (agentId) => {
    signing.ownerCards.cards = signing.ownerCards.cards.filter((candidate) => candidate.agent_id !== agentId);
  };
  const signInPosts = () => signing.requests.filter((request) => /^\/v2\/agents\/[^/]+\/sign-in$/.test(request.path));
  await signPage.goto(origin);
  await expect(signPage).toHaveTitle("(4) Goblins");
  await expect
    .poll(() => signPage.evaluate(() => window.testNotifications), { message: "each sign-in raises one notification titled by the agent" })
    .toEqual([{ title: "Codex", body: "Sign-in expired" }, ...["Gemini CLI", "Lantern", "Pi"].map((title) => ({ title, body: "Needs a sign-in" }))]);
  await signCrew.getByRole("button", { name: /^Command Center/ }).click();
  await signCard.waitFor();
  await expect(signCard).toContainText("Codex");
  await expect(signCard).toContainText("Sign-in expired");
  await expect(signCard.locator('[data-speaker="Codex"]')).toContainText("Your session expired, run the login first");
  await signCard.getByRole("button", { name: "Sign in", exact: true }).click();
  await signPage.locator('[data-feature="terminal"]').first().waitFor();
  assert.deepEqual(Object.keys(signInPosts().at(-1).body), ["operation_id"]);
  signing.ownerCards.cards[0] = { ...signing.ownerCards.cards[0], session_id: "agent-sign-in-codex" };
  await expect(signCard.locator('[data-feature="sign-in-terminal"]')).toContainText("login.example.test");
  await expect(signCard.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(0);
  for (const theme of ["night", "light"]) {
    await signPage.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
    for (const width of ["desktop", "phone"]) {
      await signPage.setViewportSize(VIEWPORTS[width]);
      if (width === "phone") await signPage.getByRole("button", { name: /^Command Center/ }).first().click();
      await signCard.waitFor();
      const found = await signPage.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `sign-in card ${theme} ${width}: ${rule}`);
      if (output) await signPage.screenshot({ path: path.join(output, `sign-in-card-${theme}-${width}.png`), fullPage: true });
    }
  }
  await signPage.evaluate(() => document.documentElement.removeAttribute("data-theme"));
  await signPage.setViewportSize(VIEWPORTS.desktop);
  signedIn("codex");
  await expect(signPage).toHaveTitle("(3) Goblins");
  await expect(signCard).toContainText("Gemini CLI");
  await expect(signCard).not.toContainText("Sign-in expired");
  await signCard.getByRole("button", { name: "Sign in", exact: true }).click();
  await signCard.getByRole("button", { name: "Sign in Gemini CLI with Device code", exact: true }).click();
  await expect.poll(() => signInPosts().at(-1)?.body.method_id).toBe("device-login");
  signedIn("gemini");
  await expect(signCard).toContainText("Lantern");
  await signCard.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(signCard.locator('[data-feature="sign-in-link"]')).toContainText("login.example.test");
  await expect(signCard.getByRole("link", { name: "Open login.example.test" })).toHaveAttribute("href", SIGN_IN_LINK);
  releaseLantern();
  await expect(signCard.locator('[data-feature="sign-in-link"]')).toHaveCount(0);
  signedIn("lantern");
  await expect(signCard).toContainText("Pi");
  await signCard.getByRole("button", { name: "Sign in", exact: true }).focus();
  await signPage.keyboard.press("Enter");
  await expect(signCard).toContainText(SIGN_IN_REASON);
  signedIn("pi");
  await expect(signPage).toHaveTitle("Goblins");
  await expect(signCenter).toContainText("Nothing needs you");
  await signPage.close();
  shownPage = page;

  const keyed = fixtureFor("waiting-key");
  keyed.ownerCards.cards.push(keyCard("key-payments", { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: ["claude-code"] }, { asked_by: { role: "goblin", chat_id: "pip-chat" }, why: "Charge the test card", created_at_ms: Date.now() - 30_000 }));
  const typed = ["hidden", "value", String(Date.now())].join("-");
  const consoleText = [];
  const keyPage = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: "UTC" });
  keyPage.on("pageerror", (error) => errors.push(error.message));
  keyPage.on("console", (message) => {
    consoleText.push(message.text());
    if (message.type() !== "error") return;
    const { url } = message.location();
    if (isUnservedRoute(url) || keyed.failedOnPurpose.has(url)) return;
    errors.push(message.text());
  });
  await keyPage.addInitScript(stubNotifications);
  await keyed.install(keyPage);
  shownPage = keyPage;
  const keyCenter = keyPage.locator('[data-feature="command-center"]');
  const keyCardShown = keyCenter.locator('[data-feature="key-card"]');
  await keyPage.goto(origin);
  await expect(keyPage).toHaveTitle("(2) Goblins");
  await expect
    .poll(() => keyPage.evaluate(() => window.testNotifications), { message: "each key card raises one notification titled by its project" })
    .toEqual([
      { title: "Atlas", body: "Needs a key" },
      { title: "Atlas", body: "Needs a key" },
    ]);
  await keyPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Command Center/ }).click();
  await keyCardShown.waitFor();
  await expect(keyCardShown).toContainText("OpenRouter");
  await expect(keyCardShown.locator('[data-speaker="CEO"]')).toContainText("Make the hero image");
  await expect(keyCardShown).toContainText("Every agent signed in with OpenRouter receives it, in every project");
  for (const theme of ["night", "light"]) {
    await keyPage.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
    for (const width of ["desktop", "phone"]) {
      await keyPage.setViewportSize(VIEWPORTS[width]);
      if (width === "phone") await keyPage.getByRole("button", { name: /^Command Center/ }).first().click();
      await keyCardShown.waitFor();
      const found = await keyPage.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `key card ${theme} ${width}: ${rule}`);
      if (output) await keyPage.screenshot({ path: path.join(output, `key-card-${theme}-${width}.png`), fullPage: true });
    }
  }
  await keyPage.evaluate(() => document.documentElement.removeAttribute("data-theme"));
  await keyPage.setViewportSize(VIEWPORTS.desktop);
  await expect(keyPage.getByRole("complementary", { name: "Crew" })).toHaveCount(1);
  const field = keyCardShown.getByLabel("Key", { exact: true });
  await expect(field).toHaveAttribute("type", "password");
  await field.fill(typed);
  await keyCardShown.getByRole("button", { name: "Save", exact: true }).click();
  await expect(keyPage).toHaveTitle("(1) Goblins");
  await expect(keyCardShown).toContainText("PAYMENTS_SECRET");
  await keyCardShown.getByLabel("Key", { exact: true }).fill(typed);
  await keyCardShown.getByLabel("Key", { exact: true }).press("Enter");
  await expect(keyPage).toHaveTitle("Goblins");
  await expect(keyCenter).toContainText("Nothing needs you");
  assert.deepEqual(keyed.ownerCards.savedSecrets, [
    { provider: "openrouter", secret: typed },
    { project: "atlas", variable: "PAYMENTS_SECRET", secret: typed, agent_ids: ["claude-code"] },
  ]);
  const carrying = keyed.requests.filter((request) => JSON.stringify(request.body ?? "").includes(typed)).map((request) => request.path);
  assert.deepEqual(carrying, ["/v2/keys/openrouter", "/v2/projects/atlas/environment/PAYMENTS_SECRET"]);
  assert.equal((await keyPage.content()).includes(typed), false);
  assert.equal(await keyPage.evaluate((value) => JSON.stringify({ ...localStorage }).includes(value) || JSON.stringify({ ...sessionStorage }).includes(value), typed), false);
  assert.equal(consoleText.some((text) => text.includes(typed)), false);
  keyed.ownerCards.cards.push(keyCard("key-later", { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter" }));
  await keyPage.locator('[data-feature="key-card"]').getByRole("button", { name: "Decline", exact: true }).click();
  await expect(keyPage.locator('[data-feature="key-card"]')).toHaveCount(0);
  assert.deepEqual(keyed.requests.filter((request) => request.path === "/v2/cards/key-later/decline").map((request) => request.body), [{}]);
  await keyPage.close();
  shownPage = page;

  const asked = fixtureFor("waiting-elicitation");
  asked.ownerCards.cards.push(
    elicitationCard("ask-address", { kind: "address", url: DEVICE_ADDRESS, host: "login.example.com" }, { message: "Approve this device", created_at_ms: Date.now() - 30_000 }),
    elicitationCard("ask-refused", { kind: "field", label: "Account" }, { message: "Which account?", created_at_ms: Date.now() - 10_000 }),
  );
  const askPage = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: "UTC" });
  askPage.on("pageerror", (error) => errors.push(error.message));
  askPage.on("console", (message) => {
    consoleText.push(message.text());
    if (message.type() !== "error") return;
    const { url } = message.location();
    if (isUnservedRoute(url) || asked.failedOnPurpose.has(url)) return;
    errors.push(message.text());
  });
  await askPage.addInitScript(stubNotifications);
  await asked.install(askPage);
  await askPage.context().route("https://login.example.com/**", (route) => route.fulfill({ body: "Approve" }));
  shownPage = askPage;
  const askCard = askPage.locator('[data-feature="elicitation-card"]');
  await askPage.goto(origin);
  await askPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Command Center/ }).click();
  await expect(askCard.locator('[data-speaker="Gemini CLI"]')).toContainText("Enter the code from your browser");
  const code = ["device", String(Date.now())].join("-");
  const codeField = askCard.getByLabel("Answer", { exact: true });
  await expect(codeField).toHaveAttribute("type", "password");
  for (const theme of ["night", "light"]) {
    await askPage.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
    const found = await askPage.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `question card ${theme}: ${rule}`);
    if (output) await askPage.screenshot({ path: path.join(output, `elicitation-card-${theme}.png`), fullPage: true });
  }
  await askPage.evaluate(() => document.documentElement.removeAttribute("data-theme"));
  await codeField.fill(code);
  await codeField.press("Enter");
  await expect(askCard).toContainText("login.example.com");
  await expect(askCard).toContainText(DEVICE_ADDRESS);
  assert.equal(asked.requests.filter((request) => request.path.endsWith("/answer")).length, 1, "an address is answered only by the owner's press");
  const opened = askPage.waitForEvent("popup");
  await askCard.getByRole("link", { name: "Open login.example.com", exact: true }).click();
  assert.equal((await opened).url(), DEVICE_ADDRESS);
  await expect(askCard).toContainText("Which account?");
  await askCard.getByRole("button", { name: "Decline", exact: true }).click();
  await expect(askPage).toHaveTitle("Goblins");
  assert.deepEqual(asked.ownerCards.answers, [
    { id: "ask-code", action: "accept", value: code },
    { id: "ask-address", action: "accept" },
    { id: "ask-refused", action: "decline" },
  ]);
  assert.deepEqual(asked.requests.filter((request) => JSON.stringify(request.body ?? "").includes(code)).map((request) => request.path), ["/v2/cards/ask-code/answer"]);
  assert.equal((await askPage.content()).includes(code), false);
  assert.equal(await askPage.evaluate((value) => JSON.stringify({ ...localStorage }).includes(value) || JSON.stringify({ ...sessionStorage }).includes(value), code), false);
  assert.equal(consoleText.some((text) => text.includes(code)), false);
  await askPage.close();
  shownPage = page;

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
  console.log("Owner cards browser check passed: a command waits, runs once on the owner's press, streams its lines, closes its terminal on a clean end, keeps it on a failure, and is declined with a note; an agent that needs a sign-in waits as one card that starts the method it offers and closes once it is signed in, and one whose sign-in expired says so with the agent's words; a key the work needs goes from a masked field straight to the key routes and nowhere else; an agent's request for a code or an address is answered only by the owner, and the code goes to that answer alone.");
} catch (error) {
  if (output) await shownPage.screenshot({ path: path.join(output, "owner-cards-failure.png"), fullPage: true }).catch(() => {});
  console.error(await shownPage.locator("body").innerText().catch(() => ""));
  throw error;
} finally {
  await browser.close();
}
