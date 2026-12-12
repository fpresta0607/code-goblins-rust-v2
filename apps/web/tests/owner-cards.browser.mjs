import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, SIGN_IN_LINK, SIGN_IN_REASON, VIEWPORTS } from "./feature-driver.mjs";
import { serveOwnerCards, budgetCard, elicitationCard, isUnservedRoute, keyCard, origin, signInCard, spendCard } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const CARDS_NOT_UNDERSTOOD = "The controller returned cards this screen does not understand.";
const DEVICE_ADDRESS = "https://login.example.com/device?user=1";
const STACKED = String.fromCharCode(0x301, 0x30d, 0x30e, 0x344);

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

const errors = [];
const consoleText = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
let shownPage;

const openPage = async (fixture) => {
  const page = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: "UTC" });
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    consoleText.push(message.text());
    if (message.type() !== "error") return;
    const { url } = message.location();
    if (isUnservedRoute(url) || fixture.failedOnPurpose.has(url)) return;
    errors.push(message.text());
  });
  await page.addInitScript(stubNotifications);
  await fixture.install(page);
  shownPage = page;
  await page.goto(origin);
  return page;
};
const openCommandCenter = async (page) => {
  const commandCenter = page.locator('[data-feature="command-center"]');
  const crew = page.getByRole("complementary", { name: "Crew" });
  if ((await crew.count()) === 0) await page.getByRole("button", { name: /^Command Center/ }).first().click();
  else if ((await commandCenter.count()) === 0) await crew.getByRole("button", { name: /^Command Center/ }).click();
  await commandCenter.waitFor();
};
const smallTargets = (page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('[data-feature="command-center"] button')]
      .map((button) => ({ button, box: button.getBoundingClientRect() }))
      .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
      .map(({ button, box }) => `${button.getAttribute("aria-label") ?? button.textContent}:${Math.round(box.width)}x${Math.round(box.height)}`),
  );
const review = async (page, name, shown) => {
  const crew = page.getByRole("complementary", { name: "Crew" });
  for (const theme of ["night", "light"]) {
    await page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await openCommandCenter(page);
      await shown.waitFor();
      if (["update", "stopped", "shipped"].includes(name)) {
        await expect(shown.getByRole("button", { name: "Dismiss", exact: true })).toHaveCount(width === "phone" ? 0 : 1);
      }
      await shown.scrollIntoViewIfNeeded();
      await page.mouse.move(0, 0);
      await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
      });
      const label = `${name} ${theme} ${width}`;
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
      if (width === "phone") assert.deepEqual(await smallTargets(page), [], `${label}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`), fullPage: true });
      }
    }
  }
  await page.evaluate(() => document.documentElement.removeAttribute("data-theme"));
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
};

try {
  const events = fixtureFor("crew");
  const digest = "a".repeat(64);
  serveOwnerCards(events, ["waiting-review", "waiting-update", "shipped", "ceo-stopped"].flatMap((state) => fixtureFor(state).ownerCards.cards));
  events.ownerCards.cards.push(spendCard("spend-first", { created_at_ms: 5 }), spendCard("spend-next", { created_at_ms: 6 }));
  events.ownerCards.approvals.push(spendCard("spend-standing"));
  const eventPage = await openPage(events);
  await eventPage.emulateMedia({ reducedMotion: "reduce" });
  await openCommandCenter(eventPage);
  const eventCenter = eventPage.locator('[data-feature="command-center"]');
  const pending = eventCenter.locator('[data-feature="spend-card"]');
  await expect(eventPage).toHaveTitle("(6) Goblins");
  await expect(pending).toContainText("1 of 6");
  await pending.getByRole("button", { name: "Decline", exact: true }).focus();
  await eventPage.keyboard.press("2");
  await expect(pending).toContainText("1 of 5");
  await pending.getByRole("button", { name: "Allow", exact: true }).focus();
  await eventPage.keyboard.press("1");
  await expect(eventPage).toHaveTitle("(4) Goblins");
  assert.deepEqual(events.requests.filter(({ path }) => path.startsWith("/v2/cards/")).map(({ path }) => path), [
    "/v2/cards/spend-first/allow",
    "/v2/cards/spend-next/decline",
  ]);
  assert.deepEqual(events.ownerCards.approvals.map(({ id }) => id), ["spend-standing"]);
  const reviewCard = eventCenter.locator('[data-feature="review-card"]');
  await expect(reviewCard).toContainText("verify-login");
  await review(eventPage, "review", reviewCard);
  await reviewCard.getByRole("button", { name: "Merge" }).focus();
  await eventPage.keyboard.press("3");
  for (const [kind, text] of [["update", "1.2.0"], ["stopped", "Turn failed"], ["shipped", "Search ranking"]]) {
    const card = eventCenter.locator(`[data-frame][data-feature="notice-${kind}"]`);
    await expect(card).toContainText(text);
    await review(eventPage, kind, card);
    await card.getByRole("button", { name: "Dismiss" }).focus();
    await eventPage.keyboard.press("1");
  }
  await expect(eventPage).toHaveTitle("Goblins");
  assert.equal(events.ownerCards.cards.length, 0);
  assert.deepEqual(events.requests.filter((request) => request.path.endsWith("/rules/decisions")).map((request) => request.body), [{ sha256: digest }]);
  await eventPage.close();

  const asking = fixtureFor("crew");
  Object.assign(asking.question, { answer: null, chat_id: "pip-chat", choices: Array.from({ length: 9 }, (_, index) => `Option ${index + 1}`) });
  const answers = await openPage(asking);
  await openCommandCenter(answers);
  const inbox = answers.locator('[data-feature="command-center"]');
  const question = inbox.locator('[data-feature="question-card"]');
  await question.getByRole("radio").first().focus();
  await answers.keyboard.press("9");
  await expect(question.getByRole("radio", { name: "Option 9" })).toHaveAttribute("aria-checked", "true");
  await question.getByRole("radio", { name: "Other" }).click();
  await question.getByLabel("Your answer").fill("Check the screenshot.");
  await question.locator('input[type="file"]').setInputFiles([
    { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("Check the login form") },
    { name: "login.png", mimeType: "image/png", buffer: Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]) },
  ]);
  await expect(question.getByRole("button", { name: "Remove login.png" })).toBeVisible();
  await expect(question.getByRole("button", { name: "Send decision" })).toBeEnabled();
  if (output) await question.screenshot({ path: path.join(output, "question-files-night-desktop.png") });
  await question.getByRole("button", { name: "Send decision" }).click();
  await inbox.getByRole("button", { name: "Answer history" }).click();
  assert.equal(asking.attachmentUploads.length, 2);
  assert.ok(asking.attachmentUploads.every((file) => file.chat === "pip-chat"));
  const first = asking.requests.find((request) => request.path.endsWith("/release-order/answer")).body;
  assert.deepEqual(first.attachments.toSorted(), asking.attachmentUploads.map((file) => file.id).toSorted());
  await inbox.getByRole("button", { name: "Correct", exact: true }).click();
  await inbox.getByLabel("Correction").fill("Check the header first.");
  await inbox.getByRole("button", { name: "Send correction" }).click();
  await expect(inbox).toContainText("Correction 1: Check the header first.");
  await expect(inbox).toContainText("Check the screenshot.");
  assert.deepEqual(asking.question.answer, { kind: "custom", text: "Check the screenshot." });
  const history = inbox.getByRole("region", { name: "Answer history" });
  if (output) await history.screenshot({ path: path.join(output, "answer-history-night-desktop.png") });
  await history.getByRole("button", { name: "Correct", exact: true }).click();
  await history.getByLabel("Correction").fill("Unsent draft");
  asking.question.corrections.push({ revision: 3, text: "Follow the updated design.", decided_by: { kind: "desktop" }, created_at_ms: Date.now() });
  await expect(history).toContainText("The answer changed");
  await expect(history.getByRole("button", { name: "Send correction" })).toBeDisabled();
  await expect(history.getByLabel("Correction")).toHaveValue("Unsent draft");
  await answers.close();

  const signing = fixtureFor("waiting-sign-in");
  signing.ownerCards.cards.push(signInCard("gemini", "Gemini CLI"), signInCard("lantern", "Lantern"), signInCard("pi", "Pi"));
  signing.signInLinks.set("lantern", { url: SIGN_IN_LINK, at_ms: Date.now() });
  const signPage = await openPage(signing);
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
  const lostLink = "the login terminal stopped answering";
  const codexLink = `${origin}/v2/agents/codex/sign-in-link`;
  await signPage.route(codexLink, (route) => {
    signing.failedOnPurpose.add(route.request().url());
    return route.fulfill({ status: 503, json: { error: lostLink } });
  });
  await expect(signCard.locator('[data-feature="sign-in-terminal"]'), "the card keeps the controller's own words for a pending sign-in it cannot check").toContainText(lostLink);
  await signPage.unroute(codexLink);
  await expect(signCard.locator('[data-feature="sign-in-terminal"]')).not.toContainText(lostLink);
  await expect(signCard.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(0);
  await review(signPage, "sign-in-expired-card", signCard);
  signedIn("codex");
  await expect(signPage).toHaveTitle("(3) Goblins");
  await expect(signCard).toContainText("Gemini CLI");
  await expect(signCard).not.toContainText("Sign-in expired");
  await review(signPage, "sign-in-card", signCard);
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
  await expect(signCenter.getByText("Decisions wait here", { exact: true }), "once the last sign-in is done the Command Center is empty").toBeVisible();
  await signPage.close();

  const keyed = fixtureFor("waiting-key");
  keyed.ownerCards.cards.push(keyCard("key-payments", { kind: "project_secret", variable: "PAYMENTS_SECRET", agent_ids: ["claude-code"] }, { asked_by: { role: "goblin", chat_id: "pip-chat" }, why: "Charge the test card", created_at_ms: Date.now() - 30_000 }));
  const typed = ["hidden", "value", String(Date.now())].join("-");
  const keyPage = await openPage(keyed);
  const keyCenter = keyPage.locator('[data-feature="command-center"]');
  const keyCardShown = keyCenter.locator('[data-feature="key-card"]');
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
  await review(keyPage, "key-card", keyCardShown);
  const field = keyCardShown.getByLabel("Key", { exact: true });
  await expect(field).toHaveAttribute("type", "password");
  await field.fill(typed);
  await keyCardShown.getByRole("button", { name: "Save", exact: true }).click();
  await expect(keyPage).toHaveTitle("(1) Goblins");
  await expect(keyCardShown).toContainText("PAYMENTS_SECRET");
  await review(keyPage, "project-secret-card", keyCardShown);
  await keyCardShown.getByLabel("Key", { exact: true }).fill(typed);
  await keyCardShown.getByLabel("Key", { exact: true }).press("Enter");
  await expect(keyPage).toHaveTitle("Goblins");
  await expect(keyCenter.getByText("Decisions wait here", { exact: true })).toBeVisible();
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

  const spending = fixtureFor("waiting-spend");
  spending.ownerCards.cards.push(
    spendCard("spend-unpriced", { model: "acme/new-model", model_name: undefined, input_price: undefined, output_price: undefined, price_list: undefined, created_at_ms: Date.now() - 30_000 }),
    spendCard("spend-unconfirmed", { model: undefined, model_name: undefined, input_price: undefined, output_price: undefined, price_list: undefined, created_at_ms: Date.now() - 15_000 }),
  );
  const title = `Fix login ${String.fromCharCode(0x26a0)}`;
  for (const card of spending.ownerCards.cards) card.quest = `Fix\nlog\u200din \u26a0\ufe0f`;
  spending.ownerCards.approvals.push(spendCard("damaged", { provider_name: null }));
  const spendPage = await openPage(spending);
  const spendCenter = spendPage.locator('[data-feature="command-center"]');
  const spendCardShown = spendCenter.locator('[data-feature="spend-card"]');
  await expect
    .poll(() => spendPage.evaluate(() => window.testNotifications), { message: "each spend card raises one notification naming the quest" })
    .toEqual([
      { title, body: "Asks to spend on a key" },
      { title, body: "Asks to spend on a key" },
      { title, body: "Asks to spend on a key" },
    ]);
  await openCommandCenter(spendPage);
  await spendCardShown.waitFor();
  await expect(spendCardShown.getByRole("list").getByText(title, { exact: true })).toBeVisible();
  await expect(spendCardShown).toContainText("Pi would start on your OpenRouter key, which OpenRouter charges for every token.");
  await expect(spendCardShown).toContainText("GLM 5.4, $1.40 in and $4.40 out per million tokens, OpenRouter's public model list, Dec 8");
  await expect(spendCardShown).toContainText("Allow covers this quest with this agent, key and model");
  await review(spendPage, "spend-card", spendCardShown);
  assert.equal(await spendCardShown.getByRole("button", { name: "Allow", exact: true }).count(), 1, "the card offers Allow and Decline and nothing that quotes the owner");
  await spendCardShown.getByRole("button", { name: "Allow", exact: true }).click();
  assert.deepEqual(spending.requests.filter((request) => request.path === "/v2/cards/spend-hero/allow").map((request) => request.body), [{}]);
  await expect(spendCardShown).toContainText("acme/new-model, price unknown");
  await expect(spendCardShown.getByRole("list").getByText(title, { exact: true })).toBeVisible();
  await review(spendPage, "spend-card-unpriced", spendCardShown);
  await spendCardShown.getByRole("button", { name: "Decline", exact: true }).click();
  assert.deepEqual(spending.requests.filter((request) => request.path === "/v2/cards/spend-unpriced/decline").map((request) => request.body), [{}]);
  await expect(spendCardShown).toContainText("Model not confirmed, price unknown");
  await expect(spendCardShown).toContainText("Allow covers this stage only");
  await review(spendPage, "spend-card-unconfirmed", spendCardShown);
  await spendCardShown.getByRole("button", { name: "Decline", exact: true }).click();
  await expect(spendCardShown).toHaveCount(0);
  assert.equal(spending.requests.filter((request) => request.path.endsWith("/allow")).length, 1, "only the press on the first card allowed anything");
  await spendPage.close();

  const asked = fixtureFor("waiting-elicitation");
  asked.ownerCards.cards.push(
    elicitationCard("ask-address", { kind: "address", url: DEVICE_ADDRESS, host: "login.example.com" }, { message: "Approve this device", created_at_ms: Date.now() - 30_000 }),
    elicitationCard("ask-refused", { kind: "field", title: "Account", receives: "Gemini CLI receives what you type" }, { message: "Which account?", created_at_ms: Date.now() - 10_000 }),
  );
  const askPage = await openPage(asked);
  await askPage.context().route("https://login.example.com/**", (route) => route.fulfill({ body: "Approve" }));
  const askCard = askPage.locator('[data-feature="elicitation-card"]');
  await askPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Command Center/ }).click();
  const agentWords = askCard.locator('[data-speaker="Gemini CLI"]');
  await expect(agentWords).toContainText("“Enter the code from your browser”");
  await expect(agentWords).toContainText("“OpenRouter key for project Atlas”");
  await expect(askCard).toContainText("Gemini CLI receives what you type");
  assert.equal(
    await askCard.evaluate((card) => {
      const outside = card.cloneNode(true);
      for (const words of outside.querySelectorAll("[data-speaker]")) words.remove();
      return outside.textContent.includes("OpenRouter");
    }),
    false,
    "the agent's title shows only as its quoted words",
  );
  const code = ["device", String(Date.now())].join("-");
  const codeField = askCard.getByLabel("Sign-in answer", { exact: true });
  await expect(codeField).toHaveAttribute("type", "password");
  await review(askPage, "elicitation-code-card", askCard);
  await codeField.fill(code);
  await codeField.press("Enter");
  await expect(askCard).toContainText("login.example.com");
  await expect(askCard).toContainText(DEVICE_ADDRESS);
  await review(askPage, "elicitation-address-card", askCard);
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


  const spent = fixtureFor("waiting-budget");
  spent.ownerCards.cards.push(budgetCard("budget-later", { task_id: "later-quest", title: "Add the export", repairs: 1, tier: "mechanical", why: "Its mechanical checking allows 1 automatic repair and all of them are used, yet the last check still failed. Nothing more changes until you look at it.", created_at_ms: Date.now() - 20_000 }));
  const spentPage = await openPage(spent);
  const spentCenter = spentPage.locator('[data-feature="command-center"]');
  const spentCard = spentCenter.locator('[data-feature="budget-card"]');
  await expect(spentPage).toHaveTitle("(2) Goblins");
  await expect
    .poll(() => spentPage.evaluate(() => window.testNotifications), { message: "each card of used up repairs raises one notification titled by its quest" })
    .toEqual([
      { title: "Fix the parser", body: "Its repairs are used up" },
      { title: "Add the export", body: "Its repairs are used up" },
    ]);
  await spentPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Command Center/ }).click();
  await spentCard.waitFor();
  await expect(spentCard).toContainText("Fix the parser");
  await expect(spentCard).toContainText("Its standard checking allows 2 automatic repairs and all of them are used, yet the last check still failed.");
  await expect(spentCard).toContainText("2 repairs used, standard checking");
  const names = await spentCard.getByRole("button").evaluateAll((buttons) => buttons.map((button) => button.getAttribute("aria-label") ?? button.textContent));
  assert.deepEqual(names, ["Previous card", "Next card", "Open quest"], "the card offers no choice about the budget, only the quest itself");
  await review(spentPage, "budget-card", spentCard);
  await spentCard.getByRole("button", { name: "Next card" }).focus();
  await spentPage.keyboard.press("1");
  const spentQuests = spentPage.locator('[data-feature="quests"]');
  await expect(spentQuests.getByRole("button", { name: /^Fix the parser/ }).and(spentQuests.locator("[aria-expanded]")), "the card opens its quest").toHaveAttribute("aria-expanded", "true");
  spent.ownerCards.cards = spent.ownerCards.cards.filter((candidate) => candidate.task_id !== "fix-parser");
  await expect(spentPage).toHaveTitle("(1) Goblins");
  const reason = "The revised plan still has no acceptance checks. Work stopped before implementation.";
  spent.ownerCards.cards = [budgetCard("plan-missing", { kind: "missing_acceptance_checks", repairs: 0, why: reason })];
  await expect(spentCard).toContainText(reason);
  await expect(spentCard).not.toContainText("repairs are used up");
  await spentPage.close();

  const broken = fixtureFor("waiting-unreadable-card");
  const brokenPage = await openPage(broken);
  await openCommandCenter(brokenPage);
  const brokenCenter = brokenPage.locator('[data-feature="command-center"]');
  const unreadable = brokenCenter.locator('[data-feature="unreadable-card"]');
  await expect(unreadable).toContainText("This card cannot be shown");
  await review(brokenPage, "unreadable-card", unreadable);
  await unreadable.getByRole("button", { name: "Decline", exact: true }).click();
  await expect(unreadable).toHaveCount(0);
  assert.deepEqual(broken.ownerCards.answers, [{ id: "ask-unreadable", action: "decline" }]);
  broken.ownerCards.cards.push(keyCard("key-stacked", { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter" }, { why: `Make e${STACKED} image` }));
  await expect(unreadable).toContainText("This card cannot be shown");
  await expect(brokenCenter).not.toContainText(STACKED);
  await unreadable.getByRole("button", { name: "Decline", exact: true }).click();
  await expect(unreadable).toHaveCount(0);
  assert.deepEqual(broken.requests.filter((request) => request.path === "/v2/cards/key-stacked/decline").map((request) => request.body), [{}]);
  const twice = keyCard("key-twice", { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter" });
  broken.ownerCards.cards.push(twice, twice);
  await expect(brokenCenter.getByText(CARDS_NOT_UNDERSTOOD)).toBeVisible();
  broken.ownerCards.cards.splice(-2);
  await expect(brokenCenter.getByText(CARDS_NOT_UNDERSTOOD)).toHaveCount(0);
  await brokenPage.close();

  const plain = fixtureFor("ready");
  const before = await openPage(plain);
  await openCommandCenter(before);
  await expect(before.locator('[data-feature="command-center"]').getByText("Decisions wait here", { exact: true })).toBeVisible();
  await expect(before).toHaveTitle("Goblins");
  await before.close();

  assert.deepEqual(errors, []);
  console.log("Owner cards browser check passed for sign-in, spending, key requests, elicitation, used repair budgets and unreadable cards.");
} catch (error) {
  if (output) await shownPage.screenshot({ path: path.join(output, "owner-cards-failure.png"), fullPage: true }).catch(() => {});
  console.error(await shownPage.locator("body").innerText().catch(() => ""));
  throw error;
} finally {
  await browser.close();
}
