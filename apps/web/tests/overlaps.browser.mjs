import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { CYCLE_REFUSAL, fixtureFor, HELD_REASON } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const PICTURE_HEIGHT = 2000;
const NOT_UNDERSTOOD = "The controller returned changes this screen does not understand.";
const MARKUP_PATH = `<img src=x onerror="document.title='owned'"><b>bold</b>.rs`;
const LONG_PATH = `${"deep/".repeat(800)}session.rs`;
const LONG_REASON = `<b>kept</b>${"x".repeat(480)}`;

const fixture = fixtureFor("overlaps");
const served = structuredClone(fixture.edits);
const servedPlans = structuredClone(fixture.plans);
const { requests } = fixture;

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block", timezoneId: "UTC" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error") return;
  const { url } = message.location();
  if (isUnservedRoute(url) || fixture.failedOnPurpose.has(url)) return;
  errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="quests"]');
const launcher = page.getByRole("region", { name: "New tile", exact: true });
const questRow = (title) => tile.getByRole("button", { name: new RegExp(`^${title}`) }).and(tile.locator("[aria-expanded]"));
const overlap = (filePath) => tile.getByRole("group", { name: `Overlap in ${filePath}`, exact: true });
const choice = tile.locator('[data-feature="quest-assignment"]');
const waitsFor = tile.locator('[data-feature="quest-waiting"]');
const changes = tile.locator('[data-feature="quest-edits"]');
const reported = tile.locator('[data-feature="quest-reported"]');
const overlaps = tile.locator('[data-feature="quest-overlaps"]');
const decisions = () => requests.filter((request) => request.path.startsWith("/v2/portfolio/overlaps/"));
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

const checkDesign = async (label) => {
  await page.mouse.move(0, 0);
  await settle();
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  const pastTheEdge = await tile.evaluate((node) => {
    const edge = node.getBoundingClientRect().right + 1;
    return [...node.querySelectorAll("*")].filter((element) => element.getBoundingClientRect().width > 0 && element.getBoundingClientRect().right > edge).map((element) => `${element.tagName.toLowerCase()}:${(element.textContent ?? "").trim().slice(0, 30)}`);
  });
  assert.deepEqual(pastTheEdge, [], `${label}: nothing in the tile runs past its edge`);
};

const picture = async (name, viewport) => {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.setViewportSize({ width: viewport.width, height: PICTURE_HEIGHT });
  await settle();
  await page.screenshot({ path: path.join(output, `${name}.png`) });
  await page.setViewportSize(viewport);
};

const review = async (name, shown, prepare = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await prepare();
      await shown.first().waitFor();
      await checkDesign(`${name} ${theme} ${label}`);
      await picture(`${name}-${theme}-${label}`, viewport);
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
  await prepare();
};

const openTile = async () => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await launcher.getByRole("button", { name: "Quests", exact: true }).click();
  await questRow("Login timeout fix").waitFor();
};

const closeTile = async () => {
  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(tile).toHaveCount(0);
};

const reopenQuest = async (title) => {
  const row = questRow(title);
  if ((await row.getAttribute("aria-expanded")) === "true") {
    await row.click();
    await expect(row).toHaveAttribute("aria-expanded", "false");
  }
  await row.click();
  await expect(row).toHaveAttribute("aria-expanded", "true");
};

const fileLine = (filePath) => changes.locator("div.flex-wrap").filter({ has: page.getByText(filePath, { exact: true }) });
const checks = tile.locator('[data-feature="quest-checks"]');
const rendered = () => page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  const heldInCrew = crew.getByRole("button", { name: /^Remember me/ });
  await expect(heldInCrew, "a held quest reads as waiting in the crew").toHaveAccessibleName("Remember me, Wren, Builder, Atlas, waiting");
  await expect(heldInCrew.getByRole("img", { name: "waiting", exact: true })).toBeVisible();

  await openTile();
  const held = questRow("Remember me");
  await expect(held, "a held quest says why in its one line").toContainText(HELD_REASON);
  await expect(held.getByRole("img", { name: "waiting", exact: true })).toBeVisible();
  await expect(held.getByRole("img", { name: /^(?:failed|done|working|idle)$/ }), "and never reads as failed, idle or at work").toHaveCount(0);
  await expect(held.locator('[data-feature="quest-held"]')).toHaveText(HELD_REASON);
  await review("overlaps-list", held);

  const banner = questRow("Session expiry banner");
  await expect(banner, "a waiting node keeps the engine's reason in its line").toContainText('waiting for quest login-fix "Login timeout fix": it claims "src/auth", which overlaps this work\'s claim "src"');
  await banner.click();
  await expect(choice).toContainText("Queued behind");
  await expect(choice).toContainText("The banner reads the timeout the fix is changing");
  await expect(choice.getByRole("button", { name: "Login timeout fix", exact: true })).toBeVisible();
  await expect(waitsFor.getByRole("button", { name: "Login timeout fix", exact: true }), "the node names the quest it waits for").toBeVisible();
  await tile.getByText("No stages yet", { exact: true }).waitFor();
  await expect(changes, "a quest not started has no changes to read").toHaveCount(0);
  await review("overlaps-queued", waitsFor);

  await questRow("Cover the expired case").click();
  await expect(choice).toContainText("Added to the session of");
  await expect(choice).toContainText("Pip already has the session open, and the test belongs with the fix");
  await expect(choice.getByRole("button", { name: "Login timeout fix", exact: true })).toBeVisible();
  await review("overlaps-joined", choice);

  await waitsFor.getByRole("button", { name: "Login timeout fix", exact: true }).click();
  await expect(questRow("Login timeout fix"), "the quest it waits for opens from its name").toHaveAttribute("aria-expanded", "true");
  await expect(questRow("Cover the expired case")).toHaveAttribute("aria-expanded", "false");
  await expect(choice).toContainText("Started as a new session");
  await expect(choice).toContainText("No running quest touches the session code");
  await expect(choice.getByRole("button"), "a new session is behind no quest").toHaveCount(0);
  await expect(waitsFor).toHaveCount(0);
  await tile.getByRole("group", { name: "Stages of Login timeout fix", exact: true }).waitFor();

  await expect(fileLine("src/auth/session.rs")).toContainText("Lines 40-52, 88");
  await expect(fileLine("src/auth/refresh.rs")).toContainText("Whole file");
  await expect(fileLine("tests/login.spec.ts")).toContainText("Lines 10-14, before 31");
  await expect(fileLine("src/auth/tokens.rs")).toContainText("Line 7");
  await expect(changes.getByText("Some changes are not listed")).toHaveCount(0);
  await expect(tile.getByRole("group", { name: "Reported, unconfirmed", exact: true })).toBeVisible();
  await expect(reported).toContainText("docs/auth.md");
  await expect(reported).toContainText("Pip");
  await expect(changes, "a goblin's report is kept apart from the engine's record").not.toContainText("docs/auth.md");
  assert.equal(await changes.locator('[data-feature="quest-reported"]').count(), 0);

  assert.deepEqual(
    await overlaps.getByRole("group").evaluateAll((groups) => groups.map((group) => group.getAttribute("aria-label"))),
    ["Overlap in src/auth/session.rs", "Overlap in src/auth/refresh.rs", "Overlap in src/auth/tokens.rs"],
    "each overlap the quest is part of, in the engine's order",
  );
  const session = overlap("src/auth/session.rs");
  await expect(session).toContainText("Within 3 lines");
  await expect(session).toContainText("Lines 40-52, 88");
  await expect(session).toContainText("Lines 44-60");
  const keepFix = session.getByRole("button", { name: "Login timeout fix continues", exact: true });
  const keepRemember = session.getByRole("button", { name: "Remember me continues", exact: true });
  await expect(keepFix, "nothing is decided without a reason").toBeDisabled();
  await expect(keepRemember).toBeDisabled();
  const refresh = overlap("src/auth/refresh.rs");
  await expect(refresh).toContainText("Decided by the CEO");
  await expect(refresh).toContainText("The timeout fix is nearly reviewed, and Remember me can start again from it");
  await expect(refresh.getByRole("button", { name: "Remember me continues instead", exact: true }), "the owner may let the other quest continue instead").toBeDisabled();
  await expect(refresh.getByRole("button", { name: /^Login timeout fix continues/ })).toHaveCount(0);
  const tokens = overlap("src/auth/tokens.rs");
  await expect(tokens).toContainText("Decided by you");
  await expect(tokens).toContainText("Token cleanup removes the code both quests touch");
  await expect(tokens.getByRole("button", { name: /continues/ }), "an overlap the owner decided offers nothing more").toHaveCount(0);
  await expect(tokens.getByRole("textbox")).toHaveCount(0);
  await review("overlaps-card", session);

  await session.getByRole("textbox", { name: "Reason for src/auth/session.rs", exact: true }).fill("  The fix is nearly reviewed  ");
  await expect(keepFix).toBeEnabled();
  let release;
  const held_back = new Promise((resolve) => {
    release = resolve;
  });
  const holdDecision = async (route) => {
    await held_back;
    await route.fallback();
  };
  await page.route("**/v2/portfolio/overlaps/*/decide", holdDecision);
  await keepFix.click();
  await expect(keepFix, "a decision on its way cannot be sent twice").toBeDisabled();
  await expect(keepRemember).toBeDisabled();
  release();
  await expect(session.locator('[data-feature="quest-owner-decision"]')).toContainText("Decided by you");
  await page.unroute("**/v2/portfolio/overlaps/*/decide", holdDecision);
  await expect(session).toContainText("The fix is nearly reviewed");
  await expect(session.getByRole("button", { name: /continues/ }), "after a decision the overlap offers nothing more").toHaveCount(0);
  await expect(session.getByRole("textbox")).toHaveCount(0);
  assert.deepEqual(decisions(), [{ path: "/v2/portfolio/overlaps/overlap-session/decide", body: { continues: "login-fix", reason: "The fix is nearly reviewed" } }], "the decision is sent as exactly the quest that continues and the reason");

  const overrule = refresh.getByRole("textbox", { name: "Reason for src/auth/refresh.rs", exact: true });
  await overrule.fill("Remember me is what the owner wants first");
  await overrule.press("Enter");
  await expect(refresh.locator('[data-feature="quest-owner-decision"]'), "the owner overrules the CEO once").toContainText("Decided by you");
  await expect(refresh.locator('[data-feature="quest-owner-decision"]').getByRole("button", { name: "Remember me", exact: true })).toBeVisible();
  await expect(refresh).not.toContainText("Decided by the CEO");
  await expect(refresh.getByRole("button", { name: /continues/ })).toHaveCount(0);
  assert.deepEqual(decisions().at(-1), { path: "/v2/portfolio/overlaps/overlap-refresh/decide", body: { continues: "remember-me", reason: "Remember me is what the owner wants first" } });

  await questRow("Token cleanup").click();
  const schema = overlap("src/auth/schema.rs");
  const decideSchema = async () => {
    await schema.getByRole("textbox", { name: "Reason for src/auth/schema.rs", exact: true }).fill("Token cleanup clears the way");
    const answered = page.waitForResponse((response) => response.url().endsWith("/v2/portfolio/overlaps/overlap-schema/decide"));
    const readAgain = page.waitForEvent("requestfinished", (request) => request.url().endsWith("/v2/tasks/token-cleanup/edits"));
    await schema.getByRole("button", { name: "Token cleanup continues", exact: true }).click();
    await answered;
    await readAgain;
  };
  await decideSchema();
  await expect(schema.getByRole("alert"), "the engine's refusal is shown plainly").toHaveText(CYCLE_REFUSAL);
  await expect(schema.getByRole("button", { name: "Token cleanup continues", exact: true }), "and the overlap stays undecided").toBeEnabled();
  await expect(overlap("src/auth/tokens.rs").getByRole("button", { name: /continues/ })).toHaveCount(0);
  await review("overlaps-refused", schema.getByRole("alert"), decideSchema);
  await expect(schema.getByRole("alert")).toHaveText(CYCLE_REFUSAL);

  fixture.overlapRefusals.delete("overlap-schema");
  for (const record of fixture.edits.values()) {
    for (const shared of record.overlaps.filter((candidate) => candidate.id === "overlap-schema")) {
      shared.decision = { continues: "remember-me", decided_by: "owner", reason: "Decided from the phone", decided_at_ms: Date.now() };
    }
  }
  const sentBefore = decisions().length;
  await decideSchema();
  await expect(schema.getByRole("alert"), "a different later decision is refused with the engine's sentence").toHaveText("this overlap was already decided: remember-me continues");
  await expect(schema.locator('[data-feature="quest-owner-decision"]'), "and the card then shows the decision that stands").toContainText("Decided from the phone");
  await expect(schema.getByRole("button", { name: /continues/ })).toHaveCount(0);
  assert.equal(decisions().length, sentBefore + 1, "a refused decision is never sent again by itself");

  await questRow("Remember me").click();
  await expect(choice).toContainText("Remember me starts from the sign-in form");
  await expect(changes.getByText("Some changes are not listed", { exact: true }), "an incomplete record says so").toBeVisible();
  await expect(changes.getByText("more files changed than the engine records", { exact: true })).toBeVisible();
  await expect(fileLine("src/auth/refresh.rs")).toContainText("Before line 12");
  await expect(reported).toHaveCount(0);
  await review("overlaps-held", changes.getByText("Some changes are not listed", { exact: true }));

  fixture.edits.delete("login-fix");
  fixture.plans.splice(0, fixture.plans.length);
  await closeTile();
  await openTile();
  const editsRead = page.waitForEvent("requestfinished", (request) => request.url().endsWith("/v2/tasks/login-fix/edits"));
  await questRow("Login timeout fix").click();
  await tile.getByRole("group", { name: "Stages of Login timeout fix", exact: true }).waitFor();
  await checks.waitFor();
  assert.equal((await (await editsRead).response()).status(), 404, "the older engine does not serve changes");
  await rendered();
  await expect(changes, "an older engine leaves the card as it is today").toHaveCount(0);
  await expect(overlaps).toHaveCount(0);
  await expect(choice).toHaveCount(0);
  await expect(tile.getByRole("alert"), "with no error").toHaveCount(0);
  await review("overlaps-older-engine", checks);

  fixture.plans.push(...structuredClone(servedPlans));
  const hostile = structuredClone(served.get("login-fix"));
  hostile.files = [{ ...hostile.files[0], path: MARKUP_PATH }, { ...hostile.files[1], path: LONG_PATH }];
  hostile.overlaps[2].decision.reason = LONG_REASON;
  fixture.edits.set("login-fix", hostile);
  await reopenQuest("Login timeout fix");
  await expect(changes.getByText(MARKUP_PATH, { exact: true }), "markup in a path is drawn as text").toBeVisible();
  await expect(tile.locator("img[src='x']")).toHaveCount(0);
  await expect(changes.locator("b")).toHaveCount(0);
  const longShown = await changes.getByText(/session\.rs$/).first().textContent();
  assert.equal(Array.from(longShown).length, 160, "a very long path is cut");
  assert.ok(longShown.startsWith("…") && longShown.endsWith("/session.rs"), "and keeps the file's name");
  await expect(overlap("src/auth/tokens.rs").getByText(LONG_REASON, { exact: true }), "a long reason with markup is drawn whole as text").toBeVisible();
  await expect(tile.locator("b")).toHaveCount(0);
  assert.notEqual(await page.title(), "owned");
  await review("overlaps-hostile", changes.getByText(MARKUP_PATH, { exact: true }));

  hostile.files = [{ ...hostile.files[0], path: `src/auth/session.rs${String.fromCharCode(10)}src/auth/forged.rs` }];
  await reopenQuest("Login timeout fix");
  await expect(tile.getByRole("alert"), "a path with a control character refuses the whole record").toContainText(NOT_UNDERSTOOD);
  await expect(changes).toHaveCount(0);
  await expect(overlaps).toHaveCount(0);
  await expect(tile.getByText("src/auth/forged.rs")).toHaveCount(0);

  hostile.files = served.get("login-fix").files;
  hostile.overlaps[0] = { ...hostile.overlaps[0], path: `src/${String.fromCharCode(0x202e)}sr.exe` };
  await reopenQuest("Login timeout fix");
  await expect(tile.getByRole("alert"), "an overlap path that reverses its reading refuses the whole record").toContainText(NOT_UNDERSTOOD);

  fixture.edits.set("login-fix", structuredClone(served.get("login-fix")));
  fixture.plans[0].runs[0].nodes[0].assignment.reason = `Fine${String.fromCharCode(10)}and forged`;
  await closeTile();
  await openTile();
  await expect(tile.getByRole("alert"), "a CEO's reason with a control character refuses the plans whole").toHaveText("The controller returned a response this screen does not understand.");
  await expect(questRow("Session expiry banner")).toHaveCount(0);
  await expect(tile.getByText("and forged")).toHaveCount(0);

  assert.ok(requests.every((request) => request.path.startsWith("/v2/portfolio/overlaps/")), "the card writes nothing but the owner's decisions");
  assert.deepEqual(errors, []);
  console.log(
    "Overlaps browser check passed against the fixture controller: a held quest reads as waiting with its reason in the crew and the Quests tile, the CEO's choice of a new session, a queue and a join on the card and the plan node with the CEO's reason, a waiting node naming the quest it waits for and opening it, changed files and line ranges, an incomplete record with the engine's reason, a goblin's reports kept apart, overlaps in the engine's order, an owner's decision sent as exactly the quest that continues and the reason and never twice while on its way, the CEO overruled once by keyboard, a refusal and a different later decision shown in the engine's words, a decided overlap offering nothing, an older engine leaving the card unchanged with no error, markup, a very long path and a long reason drawn as text, control characters and direction overrides refused whole, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "overlaps-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
