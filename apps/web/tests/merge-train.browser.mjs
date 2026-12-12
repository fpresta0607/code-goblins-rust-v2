import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, TRAIN_HOLD_REASON, TRAIN_RETRY_NOTE, WORKSHOP_OPENED_AT } from "./feature-driver.mjs";
import { isUnservedRoute, origin, PLAIN_TRAIN_REMOVAL, POSSIBLE_MERGE_REMOVAL, TRAIN_REMOVAL_REFUSED_WHILE_AWAY } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";
import { contrastOverWall, failing } from "./wall-contrast.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const PICTURE_HEIGHT = 2000;
const NOT_UNDERSTOOD = "The controller returned a merge train this screen does not understand.";
const NOT_REMOVABLE = "only a queued, verifying, merge-queued, uncertain or parked entry can be removed";
const MARKUP_TITLE = `<img src=x onerror="document.title='owned'"><b>bold</b> fix`;
const LONG_TITLE = "t".repeat(256);
const LONG_REASON = `<b>kept</b>${"r".repeat(1013)}`;
const CLOCK = new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit", timeZone: "UTC" });
const ATLAS_HELD = "Train held since Dec 9, 2025, 11:33 AM: the default branch is broken until the release fix lands";
const STUDIO_HELD = `Train held since Dec 8, 2026, 9:40 PM: ${TRAIN_HOLD_REASON}`;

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

const fixture = fixtureFor("merge-train");
const { requests } = fixture;
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block", timezoneId: "UTC" });
const listen = (on, served) => {
  on.on("pageerror", (error) => errors.push(error.message));
  on.on("console", (message) => {
    if (message.type() !== "error") return;
    const { url } = message.location();
    if (isUnservedRoute(url) || served.failedOnPurpose.has(url)) return;
    errors.push(message.text());
  });
};
listen(page, fixture);
await page.addInitScript(stubNotifications);
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="command-center"]');
const card = tile.locator('[data-feature="landing-card"]');
const train = tile.locator('[data-feature="merge-train"]');
const project = (name) => train.getByRole("group", { name, exact: true });
const row = (title) => train.getByRole("group", { name: title, exact: true });
const heldLine = (name) => project(name).locator('[data-feature="merge-train-held"]');
const removeButton = (scope, title) => scope.getByRole("button", { name: `Remove ${title}`, exact: true });
const rowsOf = (name) => project(name).getByRole("group").evaluateAll((groups) => groups.map((group) => group.getAttribute("aria-label")));
const removals = () => requests.filter((request) => request.path.startsWith("/v2/merge-train/"));
const atlas = () => fixture.trains.get("atlas");
const studio = () => fixture.trains.get("studio");
const entryOf = (shown, id) => shown.entries.find((entry) => entry.id === id);
const isTrainRead = (address) => URL.canParse(address) && new URL(address).pathname === "/v2/merge-train";
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = (on) =>
  on.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

const openCommandCenter = async () => {
  if (await tile.isVisible()) return;
  const isPhone = (await crew.count()) === 0;
  const button = isPhone ? page.getByRole("button", { name: /^Command Center/ }).first() : crew.getByRole("button", { name: /^Command Center/ });
  await button.click();
  await tile.waitFor();
};

const checkDesign = async (label) => {
  await page.mouse.move(0, 0);
  await settle(page);
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  const pastTheEdge = await tile.evaluate((node) => {
    const edge = node.getBoundingClientRect().right + 1;
    return [...node.querySelectorAll("*")].filter((element) => element.getBoundingClientRect().width > 0 && element.getBoundingClientRect().right > edge).map((element) => `${element.tagName.toLowerCase()}:${(element.textContent ?? "").trim().slice(0, 30)}`);
  });
  assert.deepEqual(pastTheEdge, [], `${label}: nothing in the tile runs past its edge`);
  if ((await card.count()) > 0) assert.deepEqual(failing(await contrastOverWall(page, '[data-feature="landing-card"]')), [], `${label}: every line on the card keeps its contrast`);
};

const picture = async (name, viewport) => {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.setViewportSize({ width: viewport.width, height: PICTURE_HEIGHT });
  await settle(page);
  await page.screenshot({ path: path.join(output, `${name}.png`) });
  await page.setViewportSize(viewport);
};

const review = async (name, shown) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await openCommandCenter();
      if (label === "phone") await expect(train.getByRole("button", { name: /^(Hold|Release) train/ })).toHaveCount(0);
      await shown().first().scrollIntoViewIfNeeded();
      await checkDesign(`${name} ${theme} ${label}`);
      await picture(`merge-train-${name}-${theme}-${label}`, viewport);
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
  await openCommandCenter();
};

const showCard = async (name) => {
  const previous = card.getByRole("button", { name: "Previous card", exact: true });
  const next = card.getByRole("button", { name: "Next card", exact: true });
  while (await previous.isEnabled()) await previous.click();
  while ((await card.getAttribute("aria-label")) !== name && (await next.isEnabled())) await next.click();
  await expect(card).toHaveAccessibleName(name);
};

const confirmRemoval = async (scope, title) => {
  const remove = removeButton(scope, title);
  await remove.click();
  await expect(remove, "the first press only asks to confirm").toHaveText("Remove");
  await remove.click();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await expect(crew.getByRole("button", { name: "Command Center, 4 waiting", exact: true }), "each landing that needs the owner counts as a card").toBeVisible();
  await expect(page).toHaveTitle("(4) Goblins");
  const alert = page.locator('[data-feature="alert"]');
  await expect(alert, "the first landing raises the one alert").toContainText("Avatar upload");
  await expect(alert).toContainText("May have merged");
  await expect
    .poll(() => page.evaluate(() => window.testNotifications), { message: "each landing raises one desktop notification in the background" })
    .toEqual([
      { title: "Atlas", body: "May have merged" },
      { title: "Atlas", body: "Waits for your approval" },
      { title: "Atlas", body: "Landing to inspect" },
      { title: "Atlas", body: "Did not land" },
    ]);
  const notified = JSON.stringify(await page.evaluate(() => window.testNotifications));
  assert.ok(!notified.includes("rejected the push"), "a notification never carries an engine's error");
  assert.ok(!notified.includes("Export speed"), "nor a quest's title, which a goblin writes");

  await alert.getByRole("button", { name: "Open", exact: true }).click();
  await tile.waitFor();
  await expect(card).toHaveAccessibleName("May have merged: Avatar upload");
  await expect(card.locator('[data-feature="merge-train-possible-merge"]'), "a removal that may have merged says so in the engine's sentence").toHaveText(POSSIBLE_MERGE_REMOVAL);
  await expect(card).toContainText("Removed, may have merged, position 2");
  await expect(card).toContainText("1 of 4");
  await expect(card.getByRole("button", { name: /^Remove/ }), "a removed entry offers no removal").toHaveCount(0);
  await review("possible-merge", () => card);

  await card.getByRole("button", { name: "Next card", exact: true }).click();
  await expect(card).toHaveAccessibleName("Waits for your approval: Sign-in session expiry");
  await expect(card).toContainText("task sign-in is Critical: touches the sign-in path");
  await expect(card).toContainText("Waiting for you, position 5");
  await expect(removeButton(card, "Sign-in session expiry"), "a parked entry can be removed").toBeVisible();
  await review("card-waiting", () => card);
  await card.getByRole("button", { name: "Next card", exact: true }).click();
  await expect(card).toHaveAccessibleName("Landing to inspect: Search ranking");
  await expect(card).toContainText("its merge queue step did not finish by its deadline; the last attempt said: the host did not answer");
  await expect(removeButton(card, "Search ranking")).toBeVisible();
  await card.getByRole("button", { name: "Next card", exact: true }).click();
  await expect(card).toHaveAccessibleName("Did not land: Export speed");
  await expect(card).toContainText("the remote rejected the push: branch `goblins/export` already exists on the remote");
  await expect(card.getByRole("button", { name: /^Remove/ }), "the engine has no removal for a failed entry").toHaveCount(0);
  await review("card-failed", () => card);

  assert.deepEqual(await rowsOf("Atlas"), ["Sign-in session expiry", "Search ranking", "Docs update", "Export speed", "Login timeout fix", "Avatar upload"], "open entries head first, then ended ones newest first");
  assert.deepEqual(await rowsOf("Studio"), ["Palette contrast", "Theme switch"]);
  const deadline = CLOCK.format(entryOf(studio(), "land-palette").deadline_ms);
  const words = [
    ["Sign-in session expiry", "Waiting for you, position 5", "waiting", true],
    ["Search ranking", "Uncertain, position 6", "waiting", true],
    ["Docs update", "Queued, position 7", null, true],
    ["Export speed", "Failed, position 4", "waiting", false],
    ["Login timeout fix", "Landed, position 3", "done", false],
    ["Avatar upload", "Removed, may have merged, position 2", "waiting", false],
    ["Palette contrast", `Verifying, deadline ${deadline}, position 1`, "working", true],
    ["Theme switch", "Queued, position 2", null, true],
  ];
  for (const [title, detail, mark, isRemovable] of words) {
    await expect(row(title).getByText(detail, { exact: true }), `${title} reads ${detail}`).toBeVisible();
    await expect(row(title).getByRole("img", { name: /^(?:waiting|working|done|failed)$/ }), `${title} wears its mark`).toHaveCount(mark === null ? 0 : 1);
    if (mark !== null) await expect(row(title).getByRole("img", { name: mark, exact: true })).toBeVisible();
    await expect(row(title).getByRole("button", { name: /^Remove/ }), `${title} ${isRemovable ? "offers" : "does not offer"} removal`).toHaveCount(isRemovable ? 1 : 0);
  }
  await expect(row("Palette contrast")).toContainText(`Retrying: ${TRAIN_RETRY_NOTE}`);
  await expect(row("Avatar upload").locator('[data-feature="merge-train-possible-merge"]')).toHaveText(POSSIBLE_MERGE_REMOVAL);
  await review("list", () => train);

  await expect(heldLine("Atlas"), "a held train says since when it is held and the engine's reason").toHaveText(ATLAS_HELD);
  await expect(heldLine("Atlas").locator("bdi"), "the engine's reason is drawn in its own bdi").toHaveText(atlas().hold.reason);
  assert.ok(await heldLine("Atlas").evaluate((line) => line.previousElementSibling?.tagName === "H3"), "the hold heads its project's group");
  await expect(heldLine("Studio"), "a train that is not held says nothing of a hold").toHaveCount(0);
  await review("held", () => heldLine("Atlas"));

  const hold = project("Studio").getByRole("button", { name: "Hold train", exact: true });
  const reason = project("Studio").getByRole("textbox", { name: "Hold reason" });
  const place = project("Studio").getByRole("button", { name: "Hold", exact: true });
  const resume = project("Studio").getByRole("button", { name: "Release train", exact: true });
  const trainChanges = () => requests.filter(({ path }) => path.startsWith("/v2/projects/"));
  await hold.focus();
  await page.keyboard.press("Enter");
  await expect(reason).toBeFocused();
  await reason.fill("   ");
  await expect(place).toBeDisabled();
  await reason.fill("x".repeat(1025));
  await expect(project("Studio").getByRole("alert")).toHaveText("Reason exceeds 1024 bytes");
  await expect(place).toBeDisabled();
  await reason.fill("Wait for review");
  await project("Studio").getByRole("button", { name: "Cancel" }).click();
  assert.deepEqual(trainChanges(), []);
  await hold.click();
  await reason.fill("Wait for review");
  const holdPath = "/v2/projects/studio/merge-train/hold";
  const releasePath = "/v2/projects/studio/merge-train/release";
  const refuse = (route) => {
    fixture.failedOnPurpose.add(route.request().url());
    return route.fulfill({ status: 409, json: { error: "The train changed" } });
  };
  await page.route(`**${holdPath}`, refuse);
  await place.click();
  await expect(project("Studio").getByRole("alert")).toContainText("The train changed");
  await expect(reason).toHaveValue("Wait for review");
  await expect(heldLine("Studio")).toHaveCount(0);
  await page.unroute(`**${holdPath}`, refuse);
  let finishHold;
  const pendingHold = new Promise((resolve) => { finishHold = resolve; });
  await page.route(`**${holdPath}`, async (route) => {
    await pendingHold;
    await route.fallback();
  });
  await place.click();
  await expect(project("Studio").getByRole("status")).toHaveText("Holding");
  await expect(place).toHaveCount(0);
  finishHold();
  await expect(heldLine("Studio").locator("bdi")).toHaveText("Wait for review");
  await expect(heldLine("Atlas")).toHaveText(ATLAS_HELD);
  await resume.click();
  await expect(heldLine("Studio")).toBeVisible();
  assert.deepEqual(trainChanges(), [{ path: holdPath, body: { reason: "Wait for review" } }]);
  await project("Studio").getByRole("button", { name: "Release", exact: true }).click();
  await expect(hold).toBeVisible();
  await expect(heldLine("Studio")).toHaveCount(0);
  assert.deepEqual(trainChanges(), [{ path: holdPath, body: { reason: "Wait for review" } }, { path: releasePath, body: {} }]);

  await row("Search ranking").getByRole("button", { name: "Search ranking", exact: true }).click();
  const quests = page.locator('[data-feature="quests"]');
  const questRow = (title) => quests.getByRole("button", { name: new RegExp(`^${title}`) }).and(quests.locator("[aria-expanded]"));
  await expect(questRow("Search ranking"), "a quest's title opens the quest").toHaveAttribute("aria-expanded", "true");
  await quests.getByRole("button", { name: "Close tile", exact: true }).click();
  await card.getByRole("button", { name: "Open quest", exact: true }).click();
  await expect(questRow("Export speed"), "the card opens its quest too").toHaveAttribute("aria-expanded", "true");
  await quests.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(quests).toHaveCount(0);

  const removeDocs = removeButton(row("Docs update"), "Docs update");
  await removeDocs.click();
  await expect(removeDocs, "the first press turns the icon into the word").toHaveText("Remove");
  await train.getByRole("heading", { name: "Merge train", exact: true }).click();
  await expect(removeDocs, "looking away takes the word back").toHaveText("");
  assert.deepEqual(removals(), [], "nothing is sent before the second press");
  let release;
  const heldBack = new Promise((resolve) => {
    release = resolve;
  });
  const holdRemoval = async (route) => {
    await heldBack;
    await route.fallback();
  };
  await page.route("**/v2/merge-train/*/remove", holdRemoval);
  await confirmRemoval(row("Docs update"), "Docs update");
  await expect(row("Docs update").getByRole("status"), "a removal on its way says so").toHaveText("Removing");
  await expect(row("Docs update").getByRole("button", { name: /^Remove/ }), "and cannot be sent twice").toHaveCount(0);
  release();
  await expect(row("Docs update").getByText("Removed, position 7", { exact: true })).toBeVisible();
  await page.unroute("**/v2/merge-train/*/remove", holdRemoval);
  await expect(row("Docs update")).toContainText(PLAIN_TRAIN_REMOVAL);
  await expect(row("Docs update").locator('[data-feature="merge-train-possible-merge"]'), "a plain removal is not set apart").toHaveCount(0);
  assert.deepEqual(removals(), [{ path: "/v2/merge-train/land-docs/remove", body: {} }], "the removal is sent once, to the entry's own route, with nothing else");
  assert.deepEqual(await rowsOf("Atlas"), ["Sign-in session expiry", "Search ranking", "Docs update", "Export speed", "Login timeout fix", "Avatar upload"]);
  await expect(crew.getByRole("button", { name: "Command Center, 4 waiting", exact: true }), "a queued entry never needed the owner").toBeVisible();

  await showCard("Landing to inspect: Search ranking");
  await confirmRemoval(card, "Search ranking");
  await expect(card, "the card now says the merge may have happened").toHaveAccessibleName("May have merged: Search ranking");
  await expect(card.locator('[data-feature="merge-train-possible-merge"]')).toHaveText(POSSIBLE_MERGE_REMOVAL);
  await expect(row("Search ranking").getByText("Removed, may have merged, position 6", { exact: true })).toBeVisible();
  await expect(row("Search ranking").locator('[data-feature="merge-train-possible-merge"]')).toHaveText(POSSIBLE_MERGE_REMOVAL);
  assert.deepEqual(removals().at(-1), { path: "/v2/merge-train/land-search/remove", body: {} });
  await expect(crew.getByRole("button", { name: "Command Center, 4 waiting", exact: true }), "a possible merge stays in front of the owner").toBeVisible();
  await expect
    .poll(() => page.evaluate(() => window.testNotifications.slice(4)), { message: "a landing whose need changed is announced again" })
    .toEqual([{ title: "Atlas", body: "May have merged" }]);
  await review("removed", () => row("Search ranking"));

  fixture.away.turnOn();
  await expect(crew.getByRole("button", { name: "Command Center", exact: true }), "Away quiets the count").toBeVisible();
  await showCard("Waits for your approval: Sign-in session expiry");
  const sentBefore = removals().length;
  await confirmRemoval(card, "Sign-in session expiry");
  await expect(card.locator('[data-feature="merge-train-refused"]').getByRole("alert"), "the engine's refusal is shown plainly").toHaveText(TRAIN_REMOVAL_REFUSED_WHILE_AWAY);
  await expect(row("Sign-in session expiry").getByRole("alert"), "on the train's row as well").toHaveText(TRAIN_REMOVAL_REFUSED_WHILE_AWAY);
  await expect(row("Sign-in session expiry").getByText("Waiting for you, position 5", { exact: true }), "and the entry stays as it was").toBeVisible();
  assert.equal(removals().length, sentBefore + 1, "a refused removal is never sent again by itself");
  await review("refused", () => card.locator('[data-feature="merge-train-refused"]'));
  fixture.away.switch = { state: "off" };
  fixture.away.openStretch = null;
  await expect(crew.getByRole("button", { name: "Command Center, 4 waiting", exact: true })).toBeVisible();

  const isStudioRead = (url) => url.pathname === "/v2/merge-train" && url.searchParams.get("project") === "studio";
  for (const [state, stateWords] of [
    ["shipping", "Pushing"],
    ["updating", "Updating"],
  ]) {
    entryOf(studio(), "land-palette").state = "verifying";
    await expect(removeButton(row("Palette contrast"), "Palette contrast")).toBeVisible();
    const stale = structuredClone(studio());
    const serveStale = (route) => route.fulfill({ json: stale });
    await page.route(isStudioRead, serveStale);
    entryOf(studio(), "land-palette").state = state;
    const sentBefore = removals().length;
    await confirmRemoval(row("Palette contrast"), "Palette contrast");
    await expect.poll(() => removals().length, `a removal of an entry that is ${state} is sent once`).toBe(sentBefore + 1);
    await expect(row("Palette contrast").getByRole("alert"), `a step the engine will not interrupt is refused in its words while ${state}`).toHaveText(NOT_REMOVABLE);
    await page.unroute(isStudioRead, serveStale);
    await expect(row("Palette contrast").getByText(`${stateWords}, deadline ${deadline}, position 1`, { exact: true })).toBeVisible();
    await expect(row("Palette contrast").getByRole("button", { name: /^Remove/ })).toHaveCount(0);
  }

  const STATES = [
    ["committing", "Committing", "working", false],
    ["updating", "Updating", "working", false],
    ["verifying", "Verifying", "working", true],
    ["merging", "Merging", "working", false],
    ["requested", "In merge queue", "working", true],
    ["uncertain", "Uncertain", "waiting", true],
    ["awaiting_owner", "Waiting for you", "waiting", true],
    ["landed", "Landed", "done", false],
  ];
  for (const [state, stateWords, mark, isRemovable] of STATES) {
    entryOf(studio(), "land-palette").state = state;
    await expect(row("Palette contrast").getByText(new RegExp(`^${stateWords}, `)), `an entry that is ${state} reads ${stateWords}`).toBeVisible();
    await expect(row("Palette contrast").getByRole("img", { name: mark, exact: true })).toBeVisible();
    await expect(row("Palette contrast").getByRole("button", { name: /^Remove/ }), `an entry that is ${state} ${isRemovable ? "offers" : "does not offer"} removal`).toHaveCount(isRemovable ? 1 : 0);
  }

  const exportEntry = entryOf(atlas(), "land-export");
  exportEntry.reason = LONG_REASON;
  entryOf(atlas(), "land-login").title = MARKUP_TITLE;
  await expect(row(MARKUP_TITLE).getByRole("button", { name: MARKUP_TITLE, exact: true }), "markup in a title is drawn as text").toBeVisible();
  await expect(row("Export speed").getByText(LONG_REASON, { exact: true }), "a reason of 1024 bytes with markup is drawn whole as text").toBeVisible();
  await expect(tile.locator("img[src='x']")).toHaveCount(0);
  await expect(tile.locator("b")).toHaveCount(0);
  assert.notEqual(await page.title(), "owned");
  exportEntry.title = LONG_TITLE;
  await expect(row(LONG_TITLE)).toBeVisible();
  await showCard(`Did not land: ${LONG_TITLE}`);
  await review("hostile", () => row(MARKUP_TITLE));

  entryOf(atlas(), "land-login").title = `Login fix${String.fromCharCode(10)}Forged line`;
  await expect(project("Atlas").getByRole("alert"), "a title with a control character refuses the project's train whole").toContainText(NOT_UNDERSTOOD);
  await expect(project("Atlas").getByRole("alert"), "and the last good train is kept, drawn as possibly out of date").toContainText("Possibly out of date: ");
  await expect(row(MARKUP_TITLE), "with its rows").toBeVisible();
  await expect(project("Atlas").getByRole("button", { name: "Release train" })).toHaveCount(0);
  await expect(project("Atlas").getByRole("button", { name: /^Remove/ }), "and no removal on them until a fresh read").toHaveCount(0);
  await expect(tile.getByText("Forged line")).toHaveCount(0);
  await expect(row("Theme switch"), "another project's train is read on its own").toBeVisible();
  await expect(crew.getByRole("button", { name: "Command Center, 4 waiting", exact: true }), "its waiting landings stay in the count").toBeVisible();
  await expect(page).toHaveTitle("(4) Goblins");
  await showCard("Waits for your approval: Sign-in session expiry");
  await expect(card.getByRole("alert"), "a card from a train whose read failed says so").toContainText("Possibly out of date: ");
  await expect(card.getByRole("button", { name: /^Remove/ }), "and offers no removal").toHaveCount(0);
  await review("out-of-date", () => project("Atlas").getByRole("alert"));
  entryOf(atlas(), "land-login").title = "Login timeout fix";
  await expect(row("Login timeout fix"), "the train reads again once it is understood").toBeVisible();
  await expect(removeButton(card, "Sign-in session expiry"), "and removal comes back with a fresh read").toBeVisible();
  entryOf(atlas(), "land-sign-in").reason = `task sign-in is ${String.fromCharCode(0x202e)}lacitirC`;
  await expect(project("Atlas").getByRole("alert"), "a reason that reverses its reading refuses the train whole").toContainText(NOT_UNDERSTOOD);
  await project("Atlas").getByRole("button", { name: "Retry", exact: true }).click();
  await expect(project("Atlas").getByRole("alert")).toContainText(NOT_UNDERSTOOD);
  entryOf(atlas(), "land-sign-in").reason = "task sign-in is Critical";
  await expect(row("Sign-in session expiry")).toContainText("task sign-in is Critical");

  const isAtlasRead = (url) => url.pathname === "/v2/merge-train" && url.searchParams.get("project") === "atlas";
  const answerAtlasUnserved = (route) => {
    fixture.failedOnPurpose.add(route.request().url());
    return route.fulfill({ status: 404, body: "" });
  };
  await page.route(isAtlasRead, answerAtlasUnserved);
  await expect(project("Atlas").getByRole("alert"), "once a train has been read, a later 404 is an error in its group, not silence").toContainText("Request failed (404).");
  await expect(row("Theme switch"), "and another project's good read is kept").toBeVisible();
  await expect(row("Sign-in session expiry"), "as is this project's last good train").toBeVisible();
  await page.unroute(isAtlasRead, answerAtlasUnserved);
  await expect(project("Atlas").getByRole("alert"), "the train is seen again once it answers").toHaveCount(0);
  await expect(row("Sign-in session expiry")).toBeVisible();

  const servedStudio = studio();
  fixture.trains.set("studio", { project_id: "studio", hold: { reason: TRAIN_HOLD_REASON, held_at_ms: WORKSHOP_OPENED_AT }, entries: [], open_not_listed: 0 });
  await expect(heldLine("Studio"), "a held train with no entries still shows its group with the hold").toHaveText(STUDIO_HELD);
  assert.deepEqual(await rowsOf("Studio"), []);
  await review("held-empty", () => heldLine("Studio"));
  const heldReason = atlas().hold.reason;
  atlas().hold.reason = `frozen ${String.fromCharCode(0x202e)}nezorf`;
  await expect(project("Atlas").getByRole("alert"), "a hold reason that reverses its reading refuses the train whole").toContainText(NOT_UNDERSTOOD);
  await expect(heldLine("Atlas"), "and the last good hold is kept").toHaveText(ATLAS_HELD);
  atlas().hold.reason = heldReason;
  await expect(project("Atlas").getByRole("alert")).toHaveCount(0);
  atlas().hold = null;
  await expect(heldLine("Atlas"), "a released train says nothing of a hold").toHaveCount(0);
  await expect(row("Sign-in session expiry").getByText("Waiting for you, position 5", { exact: true }), "and its entries keep their own words").toBeVisible();
  fixture.trains.set("studio", servedStudio);
  await expect(row("Theme switch")).toBeVisible();
  await expect(heldLine("Studio")).toHaveCount(0);

  for (const status of [404, 405, 501]) {
    const older = fixtureFor("merge-train");
    const servedTrains = older.trains;
    older.trains = null;
    const olderPage = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block", timezoneId: "UTC" });
    listen(olderPage, older);
    await older.install(olderPage);
    const isTrainPath = (url) => url.pathname === "/v2/merge-train";
    const answerUnserved = (route) => {
      older.failedOnPurpose.add(route.request().url());
      return route.fulfill({ status, body: "" });
    };
    if (status !== 404) await olderPage.route(isTrainPath, answerUnserved);
    const asked = [];
    olderPage.on("requestfinished", (request) => {
      if (isTrainRead(request.url())) asked.push(request.url());
    });
    const answered = olderPage.waitForResponse((response) => isTrainRead(response.url()));
    await olderPage.goto(origin);
    assert.equal((await answered).status(), status, `the older engine answers ${status}`);
    const olderCrew = olderPage.getByRole("complementary", { name: "Crew" });
    await olderCrew.getByRole("button", { name: "Command Center", exact: true }).click();
    const olderTile = olderPage.locator('[data-feature="command-center"]');
    await expect(olderTile.getByText("Decisions wait here", { exact: true }), `an engine that answers ${status} leaves the Command Center as it is`).toBeVisible();
    await expect(olderTile.locator('[data-feature="merge-train"]')).toHaveCount(0);
    await expect(olderTile.getByRole("alert"), "with no error").toHaveCount(0);
    await expect(olderPage.locator('[data-feature="alert"]')).toHaveCount(0);
    await expect(olderPage).toHaveTitle("Goblins");
    const askedBefore = asked.length;
    for (let poll = 0; poll < 2; poll += 1) await olderPage.waitForRequest((request) => new URL(request.url()).pathname === "/v2/tasks");
    assert.ok(asked.length > askedBefore, `an engine that answers ${status} is asked again on the normal poll`);
    older.trains = servedTrains;
    if (status !== 404) await olderPage.unroute(isTrainPath, answerUnserved);
    await expect(olderCrew.getByRole("button", { name: "Command Center, 4 waiting", exact: true }), `an engine that answered ${status} and comes back is seen`).toBeVisible();
    await expect(olderTile.locator('[data-feature="merge-train"]')).toBeVisible();
    await olderPage.close();
  }

  assert.ok(
    requests.every((request) => request.path.startsWith("/v2/merge-train/") || [holdPath, releasePath].includes(request.path)),
    "the Command Center writes only the requested train changes",
  );
  assert.deepEqual(errors, []);
  console.log(
    "Merge train browser check passed against the fixture controller: every entry state in plain words with its mark, deadline, position, reason and retry note, open entries head first and ended ones newest first, uncertain, parked, the latest failed and a possibly merged removal raising the count, title, one alert and one notification each as other cards do, each as a card that opens its quest, a removal asked to confirm, sent once to the exact route with an empty body and shown on its way, a plain removal and one that may have merged shown in the engine's sentence, the engine's refusal while Away is on and for a step it will not interrupt, pushing or updating onto the default branch's newest tip, no removal offered where the engine has none, an older engine answering 404, 405 or 501 leaving the Command Center unchanged with no error, asked again on the normal poll and seen when it comes back, a 404 after a train was read shown as an error in its group while another project's train is kept, a train whose read later fails or is refused kept with its waiting landings in the count and the title, drawn as possibly out of date with no removal until a fresh read, markup, a 256-byte title and a 1024-byte reason drawn as text, a control character or a direction override refusing a project's train whole while another project's train still reads, a held train saying at the head of its group since when it is held and the engine's reason in its own bdi while its entries keep their own words, a held train with no entries still shown, a hidden character in the hold reason refusing the train whole and a released train saying nothing of a hold, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "merge-train-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
