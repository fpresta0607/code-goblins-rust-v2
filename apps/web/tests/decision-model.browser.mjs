import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, proposedCard, VIEWPORTS } from "./feature-driver.mjs";
import { DECISION_MODEL, isUnservedRoute, modelCard, openSettingsSection, origin, serveDecisionModel, STALE_CARD, staleSettings } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const PROVIDER = DECISION_MODEL.provider.name;
const [CHEAP, PRICED_OVER, UNPRICED] = DECISION_MODEL.choices;
const [ATLAS, LEDGER] = DECISION_MODEL.projects;
const LINE_BREAK = String.fromCharCode(10);
const RIGHT_TO_LEFT_OVERRIDE = String.fromCharCode(0x202e);
const MARKUP = `<img src=x onerror="document.title='owned'"><b>bold</b>`;
const SETTINGS_NOT_UNDERSTOOD = "The controller returned a decision model this screen does not understand.";
const PROPOSALS_NOT_UNDERSTOOD = "The controller returned proposals this screen does not understand.";
const ASKED_LINES = ["Answered debug, rules said build", "Unsure, below its confidence floor", "Not asked, project not granted", "Failed, timed out"];

const fixture = fixtureFor("decision-model");
const { requests } = fixture;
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
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const launcher = page.getByRole("region", { name: "New tile", exact: true });
const settings = page.locator('[data-feature="settings"]');
const section = settings.locator('[data-feature="settings-decision-model"]');
const confirm = section.getByRole("group", { name: "Confirm", exact: true });
const commandCenter = page.locator('[data-feature="command-center"]');
const card = commandCenter.locator('[data-feature="decision-model-card"]');
const sectionButton = (name) => section.getByRole("button", { name, exact: true });
const project = (name) => section.getByRole("checkbox", { name: new RegExp(`^${name}`) });
const writes = () => requests.filter((request) => request.path.startsWith("/v2/decision-model"));
const settingsOf = () => fixture.decisionModel.settings;
const change = (patch) => {
  const now = settingsOf();
  return {
    revision: now.revision,
    enabled: now.enabled,
    provider_id: now.provider.id,
    model_id: now.model?.is_owner_choice ? now.model.id : null,
    daily_cap: now.daily_cap,
    confidence_floor: now.confidence_floor,
    uses: now.uses,
    lane_may_go_down: now.lane_may_go_down,
    ...patch,
  };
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
  const pastTheEdge = await page.locator(scope).first().evaluate((node) => {
    const edge = node.getBoundingClientRect().right + 1;
    return [...node.querySelectorAll("*")].filter((element) => element.getBoundingClientRect().width > 0 && element.getBoundingClientRect().right > edge).map((element) => `${element.tagName.toLowerCase()}:${(element.textContent ?? "").trim().slice(0, 30)}`);
  });
  assert.deepEqual(pastTheEdge, [], `${label}: nothing runs past the edge`);
  if (width === "phone") assert.deepEqual(await smallTargets(scope), [], `${label}: touch targets are 44px`);
};

const review = async (name, scope, shown, reopen) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await reopen();
      await shown.first().waitFor();
      await shown.first().scrollIntoViewIfNeeded();
      await checkDesign(`${name} ${theme} ${width}`, width, scope);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`), fullPage: true });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
  await reopen();
};

const openLauncher = async () => {
  if ((await crew.count()) > 0) await crew.getByRole("button", { name: "Search", exact: true }).click();
  else await page.getByRole("button", { name: "New tile", exact: true }).first().click();
  await launcher.waitFor();
};
const openSettings = async () => {
  if ((await settings.count()) === 0) {
    await openLauncher();
    await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("settings");
    await launcher.getByRole("button", { name: /^Settings/ }).click();
    await settings.waitFor();
  }
  // Settings opens where it was left, so the list is only gone through the first time.
  if (!(await settings.getByRole("heading", { name: "Decision model", exact: true }).isVisible())) await openSettingsSection(settings, "Decision model");
};
const reopenSettings = async () => {
  if ((await settings.count()) > 0) await settings.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(settings).toHaveCount(0);
  await openSettings();
};
const openCommandCenter = async () => {
  if ((await commandCenter.count()) > 0) return;
  if ((await crew.count()) === 0) await page.getByRole("button", { name: /^Command Center/ }).first().click();
  else {
    await openLauncher();
    await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  }
  await commandCenter.waitFor();
};
const showConfirm = async (press) => {
  if ((await confirm.count()) === 0) await press();
  await confirm.waitFor();
};
const pressSwitchOn = () => sectionButton("Turn on decision model").click();
const answered = (suffix) => page.waitForResponse((response) => response.url().endsWith(suffix));
const holdReads = async () => {
  let release = () => {};
  const held = new Promise((resolve) => {
    release = resolve;
  });
  const hold = async (route) => {
    if (route.request().method() === "GET") await held;
    await route.fallback();
  };
  await page.route("**/v2/decision-model", hold);
  return async () => {
    release();
    await page.unroute("**/v2/decision-model", hold);
  };
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await expect(crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }), "a proposal from the CEO waits in the Command Center").toBeVisible();
  await openCommandCenter();
  const proposal = fixture.decisionModel.cards[0];
  await expect(card.locator("p > bdi"), "the card shows exactly the engine's text").toHaveText(proposal.text);
  await expect(card, "a model change carries the model's price").toContainText(`${PRICED_OVER.name} in place of ${CHEAP.name}, ${PRICED_OVER.input_price} in, ${PRICED_OVER.output_price} out per million USD, over the ceiling`);
  await expect(card).toContainText("At most 100 calls in 24 hours, now 200");
  await expect(card).toContainText(`Briefs from ${LEDGER.name} will be sent to ${PROVIDER}`);
  const isFactsFirst = await card.evaluate((node) => {
    const facts = node.querySelector("ul");
    const text = node.querySelector("p > bdi");
    return facts !== null && text !== null && (facts.compareDocumentPosition(text) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
  });
  assert.ok(isFactsFirst, "what would change comes before the CEO's words");
  await review("decision-model-card", '[data-feature="command-center"]', card, openCommandCenter);

  await openSettings();
  await expect(project(LEDGER.name)).toHaveAttribute("aria-checked", "false");
  await expect(section.getByText("14 of 200 calls", { exact: true })).toBeVisible();
  const shownSection = await section.elementHandle();
  const applied = answered("/v2/decision-model/cards/card-widen/apply");
  await card.getByRole("button", { name: "Apply", exact: true }).click();
  await applied;
  await expect(card, "an applied card leaves").toHaveCount(0);
  await expect(commandCenter.getByText("Decisions wait here", { exact: true })).toBeVisible();
  assert.deepEqual(writes(), [{ path: "/v2/decision-model/cards/card-widen/apply", body: { digest: proposal.digest } }], "apply sends the card's digest alone");
  assert.equal(settingsOf().daily_cap, 100);
  await expect(project(LEDGER.name), "the open Settings section reads again once a card is applied").toHaveAttribute("aria-checked", "true");
  await expect(section.getByText("14 of 100 calls", { exact: true })).toBeVisible();
  assert.ok(await shownSection.evaluate((node) => node.isConnected), "without being drawn again");

  const readAfter = async (change) => {
    change(settingsOf());
    settingsOf().revision += 1;
    const read = page.waitForRequest((request) => request.method() === "GET" && new URL(request.url()).pathname === "/v2/decision-model");
    await (await read).response();
  };
  await readAfter((now) => Object.assign(now, { daily_cap: 150 }));
  await expect(section.getByText("14 of 150 calls", { exact: true }), "a change made behind the app's back shows at the next read").toBeVisible();
  await readAfter((now) => Object.assign(now, { daily_cap: 100 }));
  await expect(section.getByText("14 of 100 calls", { exact: true })).toBeVisible();
  assert.ok(await shownSection.evaluate((node) => node.isConnected), "and the section is never drawn again for it");
  await settings.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(settings).toHaveCount(0);

  const declinedCard = proposedCard(settingsOf(), "card-decline");
  fixture.decisionModel.cards.push(declinedCard);
  await card.waitFor();
  const declined = answered("/v2/decision-model/cards/card-decline/decline");
  await card.getByRole("button", { name: "Decline", exact: true }).click();
  await declined;
  await expect(card).toHaveCount(0);
  assert.deepEqual(writes().at(-1), { path: "/v2/decision-model/cards/card-decline/decline", body: { digest: declinedCard.digest } }, "decline sends the card's digest alone");

  const staleCard = proposedCard(settingsOf(), "card-stale", settingsOf().revision - 1);
  fixture.decisionModel.cards.push(staleCard);
  await card.waitFor();
  const refused = answered("/v2/decision-model/cards/card-stale/apply");
  await card.getByRole("button", { name: "Apply", exact: true }).click();
  await refused;
  await expect(commandCenter.getByRole("alert"), "a stale card's refusal is shown plainly").toHaveText(STALE_CARD);
  await expect(card, "and the list reloads without it").toHaveCount(0);
  await expect(commandCenter.getByText("Decisions wait here", { exact: true })).toBeVisible();
  const revisionAfterCards = settingsOf().revision;
  await review("decision-model-card-stale", '[data-feature="command-center"]', commandCenter.getByRole("alert"), openCommandCenter);

  fixture.decisionModel.cards.push(modelCard("card-markup", settingsOf().revision, MARKUP, { project_ids: [ATLAS.id] }));
  await card.waitFor();
  await expect(card.getByText(MARKUP, { exact: true }), "markup in a card is drawn as text").toBeVisible();
  await expect(page.locator("img[src='x']")).toHaveCount(0);
  await expect(card.locator("b")).toHaveCount(0);
  fixture.decisionModel.cards = [];
  await expect(card).toHaveCount(0);
  const longWords = `The CEO proposes ${"that the decision model keep every setting it has while the owner reads this long proposal from start to end, ".repeat(10)}and nothing more.`;
  fixture.decisionModel.cards = [modelCard("card-long", settingsOf().revision, longWords, { project_ids: settingsOf().projects.filter((candidate) => candidate.may_send).map((candidate) => candidate.id) })];
  await card.waitFor();
  const more = card.getByRole("button", { name: /^\d+ more lines?$/ });
  await expect(more, "long words from the CEO are clipped and open with the app's own fold").toBeVisible();
  await expect(card.getByText("Nothing would change", { exact: true })).toBeVisible();
  await review("decision-model-card-long", '[data-feature="command-center"]', more, openCommandCenter);
  await more.click();
  await expect(more).toHaveCount(0);
  assert.ok(await card.locator("p", { has: page.locator("bdi") }).evaluate((node) => node.scrollHeight <= node.clientHeight + 1), "and the whole text shows once opened");
  fixture.decisionModel.cards = [];
  await expect(card).toHaveCount(0);
  fixture.decisionModel.cards = [modelCard("card-reversed", settingsOf().revision, `Send briefs ${RIGHT_TO_LEFT_OVERRIDE}saltA`, { project_ids: [] })];
  await expect(commandCenter.getByRole("alert").filter({ hasText: PROPOSALS_NOT_UNDERSTOOD }), "a card that reverses its reading is refused whole").toBeVisible();
  await expect(card).toHaveCount(0);
  await expect(commandCenter.getByText("saltA")).toHaveCount(0);
  fixture.decisionModel.cards = [];
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  assert.equal(settingsOf().revision, revisionAfterCards, "nothing but the presses changed the settings");

  await openSettings();
  await section.waitFor();
  await expect(sectionButton("Turn off decision model")).toBeVisible();
  await expect(section).toContainText(PROVIDER);
  await expect(section.getByText(PRICED_OVER.name, { exact: true }), "the applied card's model is the owner's").toBeVisible();
  await expect(section).toContainText(`${PRICED_OVER.input_price} in, ${PRICED_OVER.output_price} out per million USD, over the ceiling`);
  await expect(section.getByText("14 of 100 calls", { exact: true })).toBeVisible();
  await expect(section, "the day's worst case shows exactly as the engine reports it").toContainText("in 24 hours, 1 uncertain, 0.0031 USD spent, at most 0.0023 USD a call, at most 0.46 USD a day");
  await expect(section.getByText("1 USD ceiling", { exact: true })).toBeVisible();
  await expect(section.getByText("Rate limited", { exact: true }), "the last failure is shown").toBeVisible();
  await expect(project(ATLAS.name)).toHaveAttribute("aria-checked", "true");
  await expect(project(LEDGER.name)).toHaveAttribute("aria-checked", "true");
  for (const line of ASKED_LINES) await expect(section.getByText(line, { exact: true })).toBeVisible();
  await expect(section.locator("bdi", { hasText: /^debug$/ }), "what the provider answered is isolated like a name").toHaveCount(1);
  await expect(section.getByRole("alert")).toHaveCount(0);
  await review("decision-model-on", '[data-feature="settings"]', section, openSettings);

  let sent = writes().length;
  const turnedOff = change({ enabled: false });
  await sectionButton("Turn off decision model").click();
  await expect(section.getByText("Off", { exact: true })).toBeVisible();
  await expect(confirm, "turning it off asks nothing").toHaveCount(0);
  assert.deepEqual(writes().slice(sent), [{ path: "/v2/decision-model", body: turnedOff }], "turning off is one press with the whole of the settings");

  sent = writes().length;
  await pressSwitchOn();
  await expect(confirm, "turning it on says plainly whose briefs go where").toContainText(`Briefs will be sent to ${PROVIDER} from`);
  await expect(confirm.getByRole("listitem"), "one project to a line").toHaveText([ATLAS.name, LEDGER.name]);
  await expect(confirm.locator("bdi").filter({ hasText: PROVIDER }), "each name the engine gives is isolated as written").toHaveCount(1);
  assert.equal(writes().length, sent, "nothing is sent before the owner confirms");
  await review("decision-model-confirm", '[data-feature="settings"]', confirm, () => showConfirm(pressSwitchOn));
  await confirm.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(confirm).toHaveCount(0);
  assert.equal(writes().length, sent, "a cancelled confirmation sends nothing");
  await pressSwitchOn();
  const turnedOn = change({ enabled: true });
  await confirm.getByRole("button", { name: "Turn on", exact: true }).click();
  await expect(sectionButton("Turn off decision model")).toBeVisible();
  assert.deepEqual(writes().slice(sent), [{ path: "/v2/decision-model", body: turnedOn }]);

  sent = writes().length;
  const lowered = change({ daily_cap: 50 });
  await sectionButton("Lower cap").click();
  await expect(section.getByText("14 of 50 calls", { exact: true })).toBeVisible();
  const raisedCeiling = { ceiling: { per_million: 2, currency: "USD" }, revision: settingsOf().revision };
  await sectionButton("Raise ceiling").click();
  await expect(section.getByText("2 USD ceiling", { exact: true })).toBeVisible();
  assert.deepEqual(writes().slice(sent), [
    { path: "/v2/decision-model", body: lowered },
    { path: "/v2/decision-model/ceiling", body: raisedCeiling },
  ]);

  sent = writes().length;
  await section.getByRole("button", { name: new RegExp(`^${PRICED_OVER.name}`) }).click();
  const choices = section.getByRole("radiogroup", { name: "Decision model's model", exact: true });
  await expect(choices.getByRole("radio", { name: new RegExp(`^${UNPRICED.name}`) })).toContainText("No price listed, over the ceiling");
  const chosen = change({ model_id: CHEAP.id });
  await choices.getByRole("radio", { name: new RegExp(`^${CHEAP.name}`) }).click();
  await expect(choices.getByRole("radio", { name: new RegExp(`^${CHEAP.name}`) })).toHaveAttribute("aria-checked", "true");
  const automatic = change({ model_id: null });
  await choices.getByRole("radio", { name: /^Automatic/ }).click();
  await expect(choices.getByRole("radio", { name: /^Automatic/ })).toHaveAttribute("aria-checked", "true");
  assert.deepEqual(writes().slice(sent), [
    { path: "/v2/decision-model", body: chosen },
    { path: "/v2/decision-model", body: automatic },
  ], "a model is chosen with its provider, and automatic sends no model");

  sent = writes().length;
  const revoked = { revision: settingsOf().revision, project_ids: [ATLAS.id] };
  await project(LEDGER.name).click();
  await expect(project(LEDGER.name)).toHaveAttribute("aria-checked", "false");
  await expect(confirm, "revoking asks nothing").toHaveCount(0);
  await project(LEDGER.name).click();
  await expect(confirm, "granting says plainly whose briefs go where").toContainText(`Briefs from ${LEDGER.name} will be sent to ${PROVIDER}`);
  assert.equal(writes().length, sent + 1, "nothing is granted before the owner confirms");
  const granted = { revision: settingsOf().revision, project_ids: [ATLAS.id, LEDGER.id] };
  await confirm.getByRole("button", { name: "Grant", exact: true }).click();
  await expect(project(LEDGER.name)).toHaveAttribute("aria-checked", "true");
  await expect(project(LEDGER.name)).toContainText("granted by you");
  assert.deepEqual(writes().slice(sent), [
    { path: "/v2/decision-model/projects", body: revoked },
    { path: "/v2/decision-model/projects", body: granted },
  ], "each grant and revoke sends the whole list at the revision shown");

  const ledgerOf = (now) => now.projects.find((candidate) => candidate.id === LEDGER.id);
  await project(LEDGER.name).click();
  await expect(project(LEDGER.name)).toHaveAttribute("aria-checked", "false");
  const pressGrant = () => project(LEDGER.name).click();
  await showConfirm(pressGrant);
  await readAfter((now) => Object.assign(ledgerOf(now), { name: `${LEDGER.name} renamed` }));
  await expect(confirm, "a grant line closes when the project it names is renamed").toHaveCount(0);
  await readAfter((now) => Object.assign(ledgerOf(now), { name: LEDGER.name }));
  await showConfirm(pressGrant);
  await readAfter((now) => Object.assign(ledgerOf(now), { may_send: true }));
  await expect(confirm, "or granted elsewhere").toHaveCount(0);
  await readAfter((now) => {
    now.projects = now.projects.map((candidate) => (candidate.id === LEDGER.id ? { id: LEDGER.id, name: LEDGER.name, may_send: false } : candidate));
  });
  await showConfirm(pressGrant);
  const listed = settingsOf().projects;
  await readAfter((now) => {
    now.projects = now.projects.filter((candidate) => candidate.id !== LEDGER.id);
  });
  await expect(confirm, "or leaves the list").toHaveCount(0);
  await readAfter((now) => {
    now.projects = listed;
  });
  const providerBefore = settingsOf().provider;
  const modelBefore = settingsOf().model;
  await showConfirm(pressGrant);
  await readAfter((now) => {
    now.provider = { ...now.provider, id: "elsewhere" };
  });
  await expect(confirm, "a grant line closes when another provider of the same name takes over").toHaveCount(0);
  await readAfter((now) => {
    now.provider = providerBefore;
  });
  await showConfirm(pressGrant);
  await readAfter((now) => {
    now.model = { ...now.model, id: `${now.model.id}-next` };
  });
  await expect(confirm, "or the model changes").toHaveCount(0);
  await readAfter((now) => {
    now.model = modelBefore;
  });
  await showConfirm(pressGrant);
  await readAfter((now) => {
    now.enabled = !now.enabled;
  });
  await expect(confirm, "or whether briefs go at all").toHaveCount(0);
  await readAfter((now) => {
    now.enabled = !now.enabled;
  });
  await showConfirm(pressGrant);
  sent = writes().length;
  await confirm.getByRole("button", { name: "Grant", exact: true }).click();
  await expect(project(LEDGER.name)).toHaveAttribute("aria-checked", "true");
  assert.deepEqual(writes().slice(sent), [{ path: "/v2/decision-model/projects", body: { revision: settingsOf().revision - 1, project_ids: [ATLAS.id, LEDGER.id] } }], "a confirmed grant sends the project the line named");

  await sectionButton("Turn off decision model").click();
  await expect(sectionButton("Turn on decision model")).toBeVisible();
  await showConfirm(pressSwitchOn);
  await expect(confirm).toContainText(LEDGER.name);
  await readAfter((now) => Object.assign(ledgerOf(now), { may_send: false }));
  await expect(confirm, "a turn-on line closes when the granted projects change").toHaveCount(0);
  await showConfirm(pressSwitchOn);
  await readAfter((now) => {
    now.projects = now.projects.map((candidate) => ({ id: candidate.id, name: candidate.name, may_send: false }));
  });
  await expect(confirm, "or when none is left").toHaveCount(0);
  const provider = settingsOf().provider;
  await readAfter((now) => {
    now.provider = null;
  });
  await expect(sectionButton("Turn on decision model"), "with no provider named there is nothing to confirm and nothing to turn on").toBeDisabled();
  await readAfter((now) => {
    now.provider = provider;
    now.projects = listed;
  });
  await showConfirm(pressSwitchOn);
  await readAfter((now) => {
    now.provider = { ...now.provider, id: "elsewhere" };
  });
  await expect(confirm, "a turn-on line closes when another provider of the same name takes over").toHaveCount(0);
  await readAfter((now) => {
    now.provider = provider;
  });
  await showConfirm(pressSwitchOn);
  await readAfter((now) => {
    now.model = { ...now.model, id: `${now.model.id}-next` };
  });
  await expect(confirm, "or the model changes").toHaveCount(0);
  await readAfter((now) => {
    now.model = modelBefore;
  });
  await showConfirm(pressSwitchOn);
  await confirm.getByRole("button", { name: "Turn on", exact: true }).click();
  await expect(sectionButton("Turn off decision model")).toBeVisible();

  const shownRevision = settingsOf().revision;
  let releaseReads = await holdReads();
  settingsOf().revision += 3;
  settingsOf().daily_cap = 25;
  sent = writes().length;
  await sectionButton("Lower cap").click();
  await expect(section.getByRole("alert"), "a refusal is shown in the engine's words").toHaveText(staleSettings(shownRevision));
  await releaseReads();
  await expect(section.getByText("14 of 25 calls", { exact: true }), "and the settings are read again").toBeVisible();
  assert.deepEqual(writes().slice(sent), [{ path: "/v2/decision-model", body: { ...change({ daily_cap: 25 }), revision: shownRevision } }], "the refused change was the one shown");
  await sectionButton("Raise cap").click();
  await expect(section.getByText("14 of 50 calls", { exact: true })).toBeVisible();
  await expect(section.getByRole("alert")).toHaveCount(0);

  const ceilingRevision = settingsOf().revision;
  releaseReads = await holdReads();
  settingsOf().revision += 2;
  sent = writes().length;
  await sectionButton("Lower ceiling").click();
  await expect(section.getByRole("alert"), "a ceiling written at an old revision is refused like any other change").toHaveText(staleSettings(ceilingRevision));
  await releaseReads();
  assert.deepEqual(writes().slice(sent), [{ path: "/v2/decision-model/ceiling", body: { ceiling: { per_million: 1, currency: "USD" }, revision: ceilingRevision } }]);
  await expect(section.getByText("2 USD ceiling", { exact: true }), "and changes nothing").toBeVisible();
  await sectionButton("Lower ceiling").click();
  await expect(section.getByText("1 USD ceiling", { exact: true })).toBeVisible();
  await expect(section.getByRole("alert")).toHaveCount(0);

  await sectionButton("Raise cap").click();
  await expect(section.getByText("14 of 100 calls", { exact: true })).toBeVisible();
  await readAfter((now) => Object.assign(now, { daily_cap: 25, revision: 1 }));
  await expect(section.getByText("14 of 25 calls", { exact: true }), "settings reset to a lower revision show at the next read, not the last write's reply").toBeVisible();

  const older = structuredClone(settingsOf());
  let releaseOlder = () => {};
  const olderHeld = new Promise((resolve) => {
    releaseOlder = resolve;
  });
  let isOlderRead = true;
  const holdOlder = async (route) => {
    if (route.request().method() !== "GET" || !isOlderRead) return route.fallback();
    isOlderRead = false;
    await olderHeld;
    await route.fulfill({ json: { decision_model: older } });
  };
  await page.route("**/v2/decision-model", holdOlder);
  await page.waitForRequest((request) => request.method() === "GET" && new URL(request.url()).pathname === "/v2/decision-model");
  await sectionButton("Raise cap").click();
  await expect(section.getByText("14 of 50 calls", { exact: true })).toBeVisible();
  await readAfter((now) => Object.assign(now, { daily_cap: 500 }));
  releaseOlder();
  await expect(section.getByText("14 of 500 calls", { exact: true }), "a write made while an older read was on its way ends with the engine's newest settings").toBeVisible();
  await page.unroute("**/v2/decision-model", holdOlder);

  const unpriced = structuredClone(DECISION_MODEL);
  const { last_failure: _failure, ...rest } = unpriced;
  serveDecisionModel(fixture, {
    settings: {
      ...rest,
      model: { ...UNPRICED, is_owner_choice: true },
      choices: unpriced.choices.map((choice) => ({ ...choice, is_owner_choice: choice.id === UNPRICED.id })),
      window: { calls: 2, uncertain: 0, is_spend_bounded: false },
    },
    decisions: [],
  });
  await reopenSettings();
  await expect(section.getByText(UNPRICED.name, { exact: true })).toBeVisible();
  await expect(section).toContainText("No price listed, over the ceiling");
  await expect(section.getByText("2 of 200 calls", { exact: true })).toBeVisible();
  await expect(section.getByText("in 24 hours, spend not bounded in money", { exact: true }), "an unpriced model's calls carry no money and say spend is not bounded").toBeVisible();
  await expect(section.getByText("Rate limited")).toHaveCount(0);
  await expect(section.getByText("No decisions yet", { exact: true })).toBeVisible();
  await review("decision-model-unpriced", '[data-feature="settings"]', section, openSettings);

  const servedModel = fixture.decisionModel;
  fixture.decisionModel = null;
  await expect(section.getByRole("alert"), "a route that goes away after it was read is an error with the engine's status").toContainText("404");
  await expect(sectionButton("Turn off decision model"), "and Turn off stays in view with it").toBeVisible();
  await expect(section.getByRole("alert").getByRole("button", { name: "Retry", exact: true })).toBeVisible();
  await openCommandCenter();
  await expect(commandCenter.getByRole("alert").filter({ hasText: "(404)" }), "the cards say so too").toBeVisible();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(commandCenter).toHaveCount(0);
  await reopenSettings();
  await expect(section.getByRole("alert"), "a section opened again in the same session says the route went away").toContainText("404");
  await expect(sectionButton("Turn off decision model"), "and still offers Turn off with the last settings read").toBeVisible();
  await expect(section.getByText("2 of 200 calls", { exact: true })).toBeVisible();
  await review("decision-model-gone", '[data-feature="settings"]', section.getByRole("alert"), openSettings);
  const retried = page.waitForRequest((request) => request.method() === "GET" && new URL(request.url()).pathname === "/v2/decision-model");
  await section.getByRole("alert").getByRole("button", { name: "Retry", exact: true }).click();
  await retried;
  fixture.decisionModel = servedModel;
  await expect(section.getByRole("alert"), "and the section comes back once the route answers").toHaveCount(0);
  await expect(sectionButton("Turn off decision model")).toBeVisible();

  settingsOf().projects[1] = { ...settingsOf().projects[1], name: MARKUP };
  await reopenSettings();
  await expect(project(LEDGER.name)).toHaveCount(0);
  await expect(section.getByText(MARKUP, { exact: true }), "markup in a project name is drawn as text").toBeVisible();
  await expect(page.locator("img[src='x']")).toHaveCount(0);
  await expect(section.locator("b")).toHaveCount(0);
  assert.notEqual(await page.title(), "owned");
  await review("decision-model-hostile", '[data-feature="settings"]', section.getByText(MARKUP, { exact: true }), openSettings);

  const lookalike = `At${String.fromCharCode(0x200b)}${ATLAS.name.slice(2)}`;
  const joined = `${ATLAS.name}, ${LEDGER.name}`;
  await readAfter((now) => {
    now.projects = [now.projects[0], { id: LEDGER.id, name: joined, may_send: true }, { id: "orbit", name: lookalike, may_send: false }];
  });
  const boxes = section.getByRole("checkbox");
  await expect(boxes.nth(1).locator("bdi").first(), "a name holding a comma is one name").toHaveText(joined);
  await expect(boxes.nth(0), "two names that read alike show what tells them apart").toContainText(ATLAS.id);
  await expect(boxes.nth(2)).toContainText("orbit");
  await expect(boxes.nth(1)).not.toContainText(LEDGER.id);
  await sectionButton("Turn off decision model").click();
  await showConfirm(pressSwitchOn);
  await expect(confirm.getByRole("listitem")).toHaveCount(2);
  await expect(confirm.getByRole("listitem").nth(0)).toContainText(ATLAS.id);
  await expect(confirm.getByRole("listitem").nth(1).locator("bdi"), "and a comma never splits it in two").toHaveText(joined);
  await review("decision-model-lookalike", '[data-feature="settings"]', confirm, () => showConfirm(pressSwitchOn));
  await confirm.getByRole("button", { name: "Cancel", exact: true }).click();

  settingsOf().projects[1] = { ...settingsOf().projects[1], name: `Led${String.fromCharCode(0x00ad)}ger` };
  await reopenSettings();
  await expect(section.getByRole("alert"), "a project name with a soft hyphen refuses the whole reply").toContainText(SETTINGS_NOT_UNDERSTOOD);
  await expect(section.getByText(/^Led.ger$/), "nothing of it is drawn, only the last settings read").toHaveCount(0);

  settingsOf().projects[1] = { ...settingsOf().projects[1], name: `${LEDGER.name}${LINE_BREAK}Forged` };
  await reopenSettings();
  await expect(section.getByRole("alert"), "a project name with a control character refuses the whole reply").toContainText(SETTINGS_NOT_UNDERSTOOD);
  await expect(section.getByText("Forged")).toHaveCount(0);

  fixture.decisionModel = null;
  const unserved = page.waitForEvent("requestfinished", (request) => request.url().endsWith("/v2/decision-model"));
  await page.goto(origin);
  await crew.waitFor();
  await reopenSettings();
  assert.equal((await (await unserved).response()).status(), 404, "the older engine does not serve the decision model");
  const notReported = section.getByText("The decision model is not reported yet", { exact: true });
  await notReported.waitFor();
  await expect(settings.getByRole("alert"), "an older engine is not an error").toHaveCount(0);
  await review("decision-model-older-engine", '[data-feature="settings"]', notReported, openSettings);
  await openCommandCenter();
  await expect(commandCenter.getByText("Decisions wait here", { exact: true })).toBeVisible();
  await expect(commandCenter.getByRole("alert"), "and the Command Center as it is today").toHaveCount(0);
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();

  const settingsAddress = `${origin}/v2/decision-model`;
  const refuseReads = async (route) => {
    if (route.request().method() !== "GET") return route.fallback();
    fixture.failedOnPurpose.add(settingsAddress);
    await route.fulfill({ status: 500, json: { error: "engine busy" } });
  };
  await page.route("**/v2/decision-model", refuseReads);
  serveDecisionModel(fixture);
  await expect(section.getByRole("alert"), "once the decision model has answered in this session, a failing read is never silent").toContainText("engine busy (500)");
  await page.unroute("**/v2/decision-model", refuseReads);
  await expect(sectionButton("Turn off decision model"), "and the section comes back when it reads").toBeVisible();

  assert.ok(writes().every((request) => request.path.startsWith("/v2/decision-model")), "only the owner's presses write");
  assert.deepEqual(errors, []);
  console.log(
    "Decision model browser check passed against the fixture controller: a CEO proposal waits in the Command Center with the engine's exact text and what would change, applied and declined with its digest alone, a stale card refused in the engine's words and the list reloaded, markup in a card drawn as text and a reversing card refused whole; Settings shows the switch, the provider and model with their price, the cap and today's calls with what the engine reports they cost, the ceiling, the last failure, the projects and the last decisions; turning off is one press, turning on and granting say plainly whose briefs go to which provider and send nothing until confirmed, revoking is one press, each request is the exact body, a stale revision is refused in the engine's words and read again, an unpriced model shows no money, a hostile project name is drawn as text or refused whole, and an older engine says in its section that the decision model is not reported yet and leaves the Command Center as it is; both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "decision-model-failure.png"), fullPage: true });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
