import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, ROUTED_QUESTS, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin, QUEST_ROUTE } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const LINE_BREAK = String.fromCharCode(10);
const MARKUP = `<img src=x onerror="document.title='owned'"><b>eligible</b>`;
const NOT_UNDERSTOOD = "The controller returned a route this screen does not understand.";
const [PLAN, REVIEW] = QUEST_ROUTE.stages;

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
const tile = page.locator('[data-feature="quests"]');
const route = tile.locator('[data-feature="quest-route"]');
const decision = route.locator('[data-feature="quest-route-decision"]');
const stageNeeds = route.locator('[data-feature="quest-route-stage"]');
const checks = tile.locator('[data-feature="quest-checks"]');
const questRow = (title) => tile.getByRole("button", { name: new RegExp(`^${title}`) }).and(tile.locator("[aria-expanded]"));
const stageRow = (name) => route.getByRole("button", { name: new RegExp(`^${name}`) });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

const checkDesign = async (label, width) => {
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
  if (width !== "phone") return;
  const small = await tile.evaluate((node) =>
    [...node.querySelectorAll('[data-feature="quest-route"] button')]
      .map((button) => ({ button, box: button.getBoundingClientRect() }))
      .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
      .map(({ button }) => button.textContent),
  );
  assert.deepEqual(small, [], `${label}: touch targets are 44px`);
};

const review = async (name, shown, prepare) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await prepare();
      await shown.first().waitFor();
      await shown.first().scrollIntoViewIfNeeded();
      await checkDesign(`${name} ${theme} ${width}`, width);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
  await prepare();
};

const openTile = async () => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await launcher.getByRole("button", { name: "Quests", exact: true }).click();
  await questRow(ROUTED_QUESTS.changed).waitFor();
};
const closeTile = async () => {
  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(tile).toHaveCount(0);
};
const showQuest = (title) => async () => {
  const row = questRow(title);
  await row.waitFor();
  if ((await row.getAttribute("aria-expanded")) === "true") return;
  await row.click();
  await expect(row).toHaveAttribute("aria-expanded", "true");
};
const reopenQuest = async (title) => {
  const row = questRow(title);
  if ((await row.getAttribute("aria-expanded")) === "true") {
    await row.click();
    await expect(row).toHaveAttribute("aria-expanded", "false");
  }
  await showQuest(title)();
};
const showStage = (title, name) => async () => {
  await showQuest(title)();
  const row = stageRow(name);
  await row.waitFor();
  if ((await row.getAttribute("aria-expanded")) !== "true") await row.click();
  await expect(row).toHaveAttribute("aria-expanded", "true");
};
const routeRead = (taskId) => page.waitForEvent("requestfinished", (request) => request.url().endsWith(`/v2/tasks/${taskId}/route`));

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await openTile();

  await questRow(ROUTED_QUESTS.changed).click();
  await route.waitFor();
  await expect(route.getByText("Debug", { exact: true }), "a task is classed").toBeVisible();
  await expect(route.getByText("by the decision model, rules said build", { exact: true }), "and it says the decision model classed it").toBeVisible();
  await expect(decision, "what the decision model changed").toContainText("changed build to debug, lane and tier unchanged");
  await expect(stageRow("Plan")).toContainText(`${PLAN.lane} lane, ${PLAN.model}, ${PLAN.effort} effort`);
  await expect(stageRow("Review")).toContainText(`${REVIEW.lane} lane for ${REVIEW.lane_wanted}, ${REVIEW.model}`);
  await expect(stageNeeds).toHaveCount(0);
  await review("quest-route-changed", route, showQuest(ROUTED_QUESTS.changed));

  await stageRow("Plan").click();
  const radar = stageNeeds.getByRole("img", { name: /^What Plan needs against lead-model: / });
  await expect(radar, "a stage shows what it needs against the model it was routed to").toBeVisible();
  await expect(radar).toHaveAccessibleName(/coding needs 0\.7, model not known;.*tools needs 0\.8, model 1$/);
  await expect(stageNeeds.getByText("what this stage needs", { exact: true })).toBeVisible();
  await expect(stageNeeds.locator("bdi").filter({ hasText: PLAN.model }), "the model is named in the legend and in what is not known, each isolated").toHaveCount(2);
  await expect(stageNeeds.getByText(PLAN.agent, { exact: true })).toBeVisible();
  await expect(stageNeeds.getByText("then alternate and deep", { exact: true }), "the fallback").toBeVisible();
  await expect(stageNeeds.getByText(PLAN.reason, { exact: true }), "the engine's reason").toBeVisible();
  await expect(stageNeeds.getByText("Not known for lead-model: coding, reasoning, and speed", { exact: true }), "what is not known is said, never drawn as zero").toBeVisible();
  assert.equal(await radar.locator("polygon.fill-working\\/20").count(), 0, "no closed shape is drawn for a model with unknown axes");
  assert.equal(await radar.locator("rect").count(), 3, "one point for each known axis");
  await review("quest-route-stage", radar, showStage(ROUTED_QUESTS.changed, "Plan"));

  await stageRow("Review").click();
  await expect(stageNeeds.getByText("coding needs 0.7, model not known", { exact: true }), "a stage with too few needs for a radar lists them").toBeVisible();
  await expect(stageNeeds.getByText("no fallback", { exact: true })).toBeVisible();

  await questRow(ROUTED_QUESTS.notAsked).click();
  await route.waitFor();
  await expect(route.getByText("Build", { exact: true })).toBeVisible();
  await expect(route.getByText("by the rules", { exact: true })).toBeVisible();
  await expect(decision, "a task the decision model was not asked about shows the engine's reason").toContainText("not asked, the decision model is off");
  await review("quest-route-not-asked", decision, showQuest(ROUTED_QUESTS.notAsked));

  await questRow(ROUTED_QUESTS.agreed).click();
  await route.waitFor();
  await expect(route.getByText("by the decision model", { exact: true })).toBeVisible();
  await expect(decision.getByText("lane and tier unchanged", { exact: true }), "a task classed in agreement shows nothing changed").toBeVisible();

  const unrouted = routeRead("session-banner");
  await questRow(ROUTED_QUESTS.unrouted).click();
  assert.equal((await (await unrouted).response()).status(), 404, "a task with no recorded route is a 404");
  await expect(questRow(ROUTED_QUESTS.unrouted)).toHaveAttribute("aria-expanded", "true");
  await tile.getByRole("group", { name: `Stages of ${ROUTED_QUESTS.unrouted}`, exact: true }).waitFor();
  await expect(route, "and shows nothing").toHaveCount(0);
  await expect(tile.getByRole("alert"), "and no error").toHaveCount(0);

  const brokenRoute = `${origin}/v2/tasks/session-banner/route`;
  const failStore = async (request) => {
    fixture.failedOnPurpose.add(brokenRoute);
    await request.fulfill({ status: 500, json: { error: "route store unreadable" } });
  };
  await page.route(brokenRoute, failStore);
  await reopenQuest(ROUTED_QUESTS.unrouted);
  await expect(tile.getByRole("alert"), "a route the engine failed to read is an error, unlike a route never stored").toContainText("route store unreadable");
  await page.unroute(brokenRoute, failStore);
  const retried = routeRead("session-banner");
  await tile.getByRole("button", { name: "Retry", exact: true }).click();
  assert.equal((await (await retried).response()).status(), 404);
  await expect(tile.getByRole("alert"), "and Retry reads it again").toHaveCount(0);

  const routes = fixture.decisionModel.routes;
  const hostile = structuredClone(routes.get("login-fix"));
  hostile.stages[0].reason = MARKUP;
  routes.set("login-fix", hostile);
  await reopenQuest(ROUTED_QUESTS.changed);
  await stageRow("Plan").click();
  await expect(stageNeeds.getByText(MARKUP, { exact: true }), "markup in a reason is drawn as text").toBeVisible();
  await expect(page.locator("img[src='x']")).toHaveCount(0);
  await expect(route.locator("b")).toHaveCount(0);
  assert.notEqual(await page.title(), "owned");
  await review("quest-route-hostile", stageNeeds.getByText(MARKUP, { exact: true }), showStage(ROUTED_QUESTS.changed, "Plan"));

  hostile.stages[0].lane = `build${LINE_BREAK}forged`;
  await reopenQuest(ROUTED_QUESTS.changed);
  await expect(tile.getByRole("alert"), "a lane with a control character refuses the whole route").toContainText(NOT_UNDERSTOOD);
  await expect(route).toHaveCount(0);
  await expect(tile.getByText("forged")).toHaveCount(0);

  fixture.decisionModel = null;
  await closeTile();
  await openTile();
  const unserved = routeRead("login-fix");
  await questRow(ROUTED_QUESTS.changed).click();
  assert.equal((await (await unserved).response()).status(), 404, "the older engine does not serve routes");
  await tile.getByRole("group", { name: `Stages of ${ROUTED_QUESTS.changed}`, exact: true }).waitFor();
  await checks.waitFor();
  await expect(route, "an older engine leaves the quest card as it is today").toHaveCount(0);
  await expect(tile.getByRole("alert"), "with no error").toHaveCount(0);
  await review("quest-route-older-engine", checks, showQuest(ROUTED_QUESTS.changed));

  assert.deepEqual(requests, [], "the quest card writes nothing");
  assert.deepEqual(errors, []);
  console.log(
    "Quest route browser check passed against the fixture controller: a classed task shows its class and who classed it, a task the decision model changed shows what it changed and that it was the decision model's doing, a task it was not asked about shows the engine's reason, each stage shows its lane, model, effort, fallback and reason and opens to what it needs against its model with unknown axes said and never drawn as zero, a task with no recorded route and an older engine show nothing and no error, markup is drawn as text and a control character refuses the route whole; both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "quest-route-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
