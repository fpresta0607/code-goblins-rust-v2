import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, isUnservedRoute, origin, serveOwnerCards, spendCard } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const PICTURE_HEIGHT = 2000;
const NIGHT_DANGER = "rgb(255, 122, 107)";
const COMMIT = "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20";
const EARLIER_COMMIT = "9b1d3e7a2c4f6a8b0d2e4f6a8c0e2a4b6d8f0a2c";

const fixture = createFixtureController();
const { chats, tasks, gates, questChecks, rules, requests } = fixture;
const owner = serveOwnerCards(fixture);
owner.approvals.push(
  spendCard("spend-login", { task_id: "login-fix", quest: `Fix login ${String.fromCharCode(0x26a0, 0xfe0f)}` }),
  spendCard("spend-checkout", { task_id: "checkout-retry", model: undefined }),
);
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;

const turn = (id, state) => ({ id, session_id: `${id}-session`, state, text: "", created_at_ms: 1, updated_at_ms: 1 });
const chat = (id, name, kind, state) => ({ id, name, title: id, kind, cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: Date.now(), turns: [turn(`${id}-turn`, state)], takeovers: [] });
const task = (id, title, parts) => ({
  id,
  project_id: "atlas",
  title,
  state: "implementing",
  worktree: null,
  worktree_project_id: `task-${id}`,
  steps: [],
  repairs_used: 0,
  repairs_by_signature: {},
  freshness_restarts: 0,
  gate_id: null,
  verified_fingerprint: null,
  plan: null,
  review: null,
  cleanup: "retained",
  last_error: null,
  created_at_ms: 1,
  updated_at_ms: 1,
  ...parts,
});
const ran = (id, name, summary, evidence) => ({ id, name, result: "passed", summary, ran_by: { kind: "engine" }, commit: COMMIT, evidence: { receipt_id: `receipt-${id}`, findings: [], ...evidence } });
const notRun = (id, name, stepId) => ({ id, name, result: "not_run", ran_by: { kind: "goblin", step_id: stepId } });

chats.push(
  { ...chat("ceo-chat", null, "claude_code", "completed"), title: "Goblin CEO", turns: [{ ...turn("ceo-startup-v1", "completed"), text: "Start the workshop." }] },
  chat("planner-chat", "Iris", "claude_code", "completed"),
  chat("pip-chat", "Pip", "codex", "completed"),
  chat("moss-chat", "Moss", "claude_code", "running"),
  chat("checkout-plan", "Hazel", "codex", "completed"),
  chat("checkout-build", "Rollo", "codex", "completed"),
  chat("export-plan", "Fern", "codex", "queued"),
  chat("studio-plan", "Otis", "codex", "running"),
  chat("ghost-plan", null, "codex", "running"),
  chat("polish-plan", null, "codex", "completed"),
);
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set("ceo-startup-v1", [{ seq: 1, turn_id: "ceo-startup-v1", kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);

const login = task("login-fix", "Login timeout fix", {
  state: "reviewing",
  created_at_ms: 9,
  updated_at_ms: 10,
  steps: [
    { id: "plan", kind: "plan", state: "completed", chat_id: "planner-chat" },
    { id: "build", kind: "implement", state: "completed", chat_id: "pip-chat" },
    { id: "review", kind: "review", state: "running", chat_id: "moss-chat" },
  ],
});
tasks.push(
  login,
  task("checkout-retry", "Checkout retry", {
    state: "needs_attention",
    created_at_ms: 8,
    steps: [
      { id: "plan", kind: "plan", state: "completed", chat_id: "checkout-plan" },
      { id: "build", kind: "implement", state: "completed", chat_id: "checkout-build" },
      { id: "test", kind: "verify", state: "failed", gate_id: "verify-checkout" },
    ],
  }),
  task("export-speed", "Export speed", {
    created_at_ms: 7,
    waiting_reason: "Waiting for 2 GiB of available capacity.",
    steps: [{ id: "plan", kind: "plan", state: "queued", chat_id: "export-plan" }],
  }),
  task("polish", "Polish the footer", {
    state: "uncertain",
    created_at_ms: 6,
    steps: [
      { id: "plan", kind: "plan", state: "completed", chat_id: "polish-plan" },
      { id: "build", kind: "implement", state: "uncertain" },
    ],
  }),
  task("release-notes", "Write the release notes", { state: "preparing", created_at_ms: 5 }),
  task("studio-cleanup", "Tidy the palette", { project_id: "studio", created_at_ms: 10, steps: [{ id: "plan", kind: "plan", state: "running", chat_id: "studio-plan" }] }),
  task("ghost-quest", "Rename the exports", { project_id: "unregistered", created_at_ms: 11, steps: [{ id: "plan", kind: "plan", state: "running", chat_id: "ghost-plan" }] }),
);
fixture.plans.push({
  id: "plan-checkout",
  title: "Checkout retry",
  max_active: 1,
  deadline_ms: null,
  total_runs: 1,
  stopped: false,
  runs: [
    {
      number: 1,
      due_at_ms: 0,
      completed_at_ms: null,
      nodes: [{ id: "banner", task_id: "checkout-banner", project_id: "atlas", title: "Show the retry banner", priority: 0, depends_on: ["charge"], phase: "pending", task_state: null, reason: "waiting for recorded Ready dependencies" }],
    },
  ],
});
gates.push({
  id: "verify-checkout",
  project_id: "task-checkout-retry",
  session_id: "format-check",
  status: "failed",
  command: ["cargo", "test", "checkout"],
  verified_fingerprint: null,
  head: EARLIER_COMMIT,
  environment_digest: "local-default-v1",
  error: "test checkout::retry_twice failed",
  input: { algorithm: "sha256", digest: "9c1e", paths: 3, bytes: 90 },
  created_at_ms: 1,
  updated_at_ms: 1,
});
const testStage = {
  step_id: "test",
  kind: "verify",
  depends_on: ["build"],
  checks: [notRun("acceptance-tests", "Acceptance tests", "test"), notRun("product-test", "Product test", "test")],
};
const loginChecks = {
  acceptance_checks: ["Expired sessions return to sign-in", "A fresh session stays open"],
  tier: "standard",
  stages: [
    { step_id: "plan", kind: "plan", depends_on: [], checks: [ran("acceptance-written", "Acceptance written", "4 checks", {})] },
    {
      step_id: "build",
      kind: "implement",
      depends_on: ["plan"],
      checks: [
        ran("type-check", "Type check", undefined, { command: ["npx", "tsc", "--noEmit"] }),
        ran("unit-tests", "Unit tests", "212 passed", { command: ["npm", "test"], output: "tests 212\npass 212\nfail 0" }),
        ran("rules", "Rules", "6 hold", {}),
      ],
    },
    {
      step_id: "review",
      kind: "review",
      depends_on: ["build"],
      checks: [{ ...ran("independent-review", "Review", "approved", {}), ran_by: { kind: "goblin", step_id: "review" } }, notRun("security-review", "Security review", "review")],
    },
    testStage,
  ],
};
questChecks.set("login-fix", loginChecks);
rules.set("atlas", [
  { id: "timers", name: "Timers", count: 9, previous_count: 11 },
  { id: "comments", name: "Comments", count: 1204, previous_count: 2160 },
  { id: "new-documents", name: "New documents", count: 0, previous_count: 0 },
  { id: "engine-sleeps", name: "Engine sleeps", count: 12, previous_count: 11 },
]);
rules.set("studio", []);

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error" || isUnservedRoute(message.location().url)) return;
  errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

const checkDesign = async (label) => {
  await page.mouse.move(0, 0);
  await settle();
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  assert.deepEqual(await page.evaluate(outsideViewport), [], `${label}: every control is on screen`);
};

const picture = async (name, viewport) => {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.setViewportSize({ width: viewport.width, height: PICTURE_HEIGHT });
  await settle();
  await page.screenshot({ path: path.join(output, `${name}.png`) });
  await page.setViewportSize(viewport);
};

const review = async (name) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await page.locator('[data-feature="quests"]').waitFor();
      await checkDesign(`${name} ${theme} ${label}`);
      await picture(`${name}-${theme}-${label}`, viewport);
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
};

const box = async (locator) => locator.boundingBox();

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await expect(crew.getByRole("button", { name: /^Login timeout fix,/ })).toHaveCount(3);
  if (output) {
    await mkdir(output, { recursive: true });
    for (const theme of ["night", "light"]) {
      await setTheme(theme);
      await settle();
      await crew.screenshot({ path: path.join(output, `crew-sidebar-${theme}.png`) });
    }
    await setTheme("night");
  }
  const sidebarFrames = await crew.locator("picture img").evaluateAll((images) => images.map((image) => image.parentElement.parentElement.getBoundingClientRect().width));
  assert.ok(sidebarFrames.length > 0 && sidebarFrames.every((width) => width === 48), "every goblin in the crew sits in the same frame");

  await crew.getByRole("button", { name: "Search", exact: true }).click();
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  await launcher.getByRole("button", { name: "Quests", exact: true }).click();
  const tile = page.locator('[data-feature="quests"]');
  const questRow = (title) => tile.getByRole("button", { name: new RegExp(`^${title}`) });
  const projectGroup = (name) => tile.getByRole("group", { name, exact: true });

  for (const title of ["Login timeout fix", "Checkout retry", "Export speed", "Polish the footer", "Write the release notes", "Show the retry banner", "Tidy the palette", "Rename the exports"]) await questRow(title).waitFor();
  assert.deepEqual(
    await tile.locator('[data-feature="quest-project"] > h3').allTextContents(),
    ["Studio", "Atlas"],
    "each project sits where its newest quest falls",
  );
  assert.deepEqual(
    await projectGroup("Atlas").getByRole("button", { name: /./ }).evaluateAll((buttons) => buttons.map((button) => button.textContent.trim().split(/\s/)[0])),
    ["Login", "Checkout", "Export", "Polish", "Write", "Show"],
    "quests within a project are newest first, then the planned ones",
  );
  await expect(projectGroup("Studio").getByRole("button", { name: /^Tidy the palette/ })).toBeVisible();
  const ghost = questRow("Rename the exports");
  await expect(tile.locator('[data-feature="quest-project"]').getByRole("button", { name: /^Rename the exports/ })).toHaveCount(0);
  assert.ok((await box(ghost)).y > (await box(projectGroup("Atlas"))).y, "a quest whose project the engine does not report goes last");

  await expect(questRow("Login timeout fix")).toContainText("Moss");
  await expect(questRow("Login timeout fix")).not.toContainText("Atlas");
  await expect(questRow("Login timeout fix")).toHaveAccessibleName("Login timeout fix, Moss, Reviewer, working");
  await expect(questRow("Rename the exports")).toContainText("Planner");
  await expect(questRow("Export speed")).toContainText("Waiting for 2 GiB of available capacity.");
  await expect(questRow("Show the retry banner")).toContainText("waiting for recorded Ready dependencies");
  await expect(questRow("Polish the footer").getByRole("img", { name: "waiting", exact: true })).toBeVisible();
  await expect(questRow("Polish the footer")).toContainText("Builder");
  await expect(questRow("Checkout retry")).toContainText("Rollo");
  await expect(questRow("Checkout retry")).toHaveAccessibleName("Checkout retry, Rollo, Tester, failed");
  await expect(questRow("Write the release notes")).toContainText("Goblin");
  await expect(questRow("Polish the footer")).not.toContainText("waiting");

  const atlasRules = projectGroup("Atlas").getByRole("group", { name: "Rules", exact: true });
  await atlasRules.getByText("9, was 11", { exact: true }).waitFor();
  await atlasRules.getByText("1,204, was 2,160", { exact: true }).waitFor();
  await atlasRules.getByText("none", { exact: true }).waitFor();
  await expect(atlasRules.getByText("12, was 11", { exact: true })).toHaveCSS("color", NIGHT_DANGER);
  await expect(atlasRules.getByRole("img", { name: "slipped", exact: true })).toHaveCount(1);
  await expect(atlasRules).not.toContainText("Atlas");
  await projectGroup("Studio").getByRole("group", { name: "Rules", exact: true }).getByText("No rules yet", { exact: true }).waitFor();
  await review("quests-list");

  await questRow("Login timeout fix").click();
  await expect(questRow("Login timeout fix")).toHaveAttribute("aria-expanded", "true");
  const map = tile.getByRole("group", { name: "Stages of Login timeout fix", exact: true });
  const stage = (name) => map.getByRole("button", { name: new RegExp(`^${name} `) });
  const linesInto = (name) => stage(name).locator("xpath=..").locator("i.stage-line");
  await tile.getByText("Standard checking", { exact: true }).waitFor();
  await expect(tile.getByRole("group", { name: "Acceptance checks", exact: true }).getByRole("listitem")).toHaveText(loginChecks.acceptance_checks);
  await expect(map).toHaveAttribute("data-direction", "across");
  await expect(stage("Plan").getByRole("img", { name: "1 check: 1 passed", exact: true })).toBeAttached();
  await expect(stage("Build").getByRole("img", { name: "3 checks: 3 passed", exact: true })).toBeAttached();
  await expect(stage("Review").getByRole("img", { name: "working", exact: true })).toBeVisible();
  await expect(stage("Test").getByRole("img", { name: "2 checks: 2 not run", exact: true })).toBeAttached();
  const [buildBox, reviewBox, testBox] = [await box(stage("Build")), await box(stage("Review")), await box(stage("Test"))];
  assert.equal(reviewBox.x, testBox.x, "stages that run together share a column");
  assert.ok(testBox.y > reviewBox.y && reviewBox.x > buildBox.x, "the map runs left to right and branches down");
  await expect(stage("Review")).toHaveAttribute("aria-current", "true");
  await expect(linesInto("Review").first()).toHaveAttribute("data-reached", "true");
  await expect(linesInto("Test").first()).toHaveAttribute("data-reached", "false");
  await expect(map.locator("i.stage-line").first()).toHaveCSS("transition-duration", "0.18s");

  await expect(stage("Review")).toHaveAccessibleName(/^Review .*Moss the reviewer/);
  await expect(stage("Plan")).toHaveAccessibleName(/Iris the planner/);
  await expect(stage("Test")).not.toHaveAccessibleName(/the tester/);
  const reviewChecks = tile.getByRole("group", { name: "Review checks", exact: true });
  await expect(reviewChecks.locator("div").first()).toContainText("Moss the reviewer");
  await expect(reviewChecks.getByRole("button", { name: /^Review/ })).toContainText("Run by Moss on commit 4f2a91c");
  await expect(reviewChecks.getByText("Security review", { exact: true })).toBeVisible();
  await expect(reviewChecks.getByRole("button", { name: /^Security review/ })).toHaveCount(0);

  await page.evaluate(() => {
    window.questsWereNotReloaded = true;
  });
  login.steps[2].state = "completed";
  login.steps.push({ id: "test", kind: "verify", state: "running", gate_id: "verify-login" });
  login.updated_at_ms = 20;
  testStage.checks = [
    {
      ...ran("acceptance-tests", "Acceptance tests", "1 of 4 failed", {
        command: ["npm", "run", "test:browser"],
        output: "login keeps the session after 30 minutes\nexpected the dashboard, found the sign-in page",
        findings: ["The refresh timer starts after the token has expired"],
      }),
      result: "failed",
    },
    notRun("product-test", "Product test", "test"),
  ];
  await expect(stage("Review").getByRole("img", { name: "done", exact: true })).toBeVisible();
  await expect(stage("Test").getByRole("img", { name: "working", exact: true })).toBeVisible();
  await expect(linesInto("Test").first()).toHaveAttribute("data-reached", "true");
  await expect(stage("Test").getByRole("img", { name: "2 checks: 1 failed, 1 not run", exact: true })).toBeAttached();
  assert.equal(await page.evaluate(() => window.questsWereNotReloaded), true, "the map changed without a reload");

  await stage("Build").focus();
  await page.keyboard.press("Enter");
  const buildChecks = tile.getByRole("group", { name: "Build checks", exact: true });
  await expect(buildChecks.getByRole("button", { name: /^Unit tests/ })).toContainText("212 passed");
  await expect(buildChecks.getByRole("button", { name: /^Rules/ })).toContainText("6 hold");
  await expect(stage("Build")).toHaveAttribute("aria-current", "true");

  await stage("Test").click();
  const testChecks = tile.getByRole("group", { name: "Test checks", exact: true });
  const acceptance = testChecks.getByRole("button", { name: /^Acceptance tests/ });
  await expect(acceptance).toContainText("Run by the engine on commit 4f2a91c");
  await expect(acceptance).toContainText("1 of 4 failed");
  await acceptance.focus();
  await page.keyboard.press("Space");
  await expect(acceptance).toHaveAttribute("aria-expanded", "true");
  await testChecks.getByText("npm run test:browser").first().waitFor();
  await testChecks.getByText("expected the dashboard, found the sign-in page", { exact: true }).waitFor();
  await testChecks.getByText("receipt-acceptance-tests", { exact: true }).waitFor();
  await expect(testChecks).toContainText("1 failed, 1 not run");
  await expect(testChecks.getByText("To be run by the tester", { exact: true })).toBeVisible();
  assert.deepEqual(
    await testChecks.locator("i.stage-rail").evaluateAll((rails) => rails.map((rail) => rail.dataset.reached)),
    ["true", "false", "false"],
    "the line is reached as far as the checks have run",
  );
  const blockResults = (blocks) => blocks.map((block) => (block.className.includes("bg-danger") ? "failed" : block.className.includes("bg-action") ? "passed" : "not run"));
  assert.deepEqual(
    await testChecks.locator("li > span > i:not(.stage-rail)").evaluateAll(blockResults),
    await stage("Test").getByRole("img", { name: /checks?:/ }).locator("i").evaluateAll(blockResults),
    "the blocks on the line are the blocks under the stage, in the same order",
  );
  await expect(acceptance.locator("xpath=ancestor::li[1]").locator("i:not(.stage-rail)")).toHaveCSS("outline-style", "solid");
  await expect(acceptance).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  const [rowBox, shellBox] = [await box(acceptance), await box(testChecks.locator('[data-feature="quest-check-evidence"] > div').first())];
  assert.ok(shellBox.y - (rowBox.y + rowBox.height) >= 12, "the evidence is set apart from its check");

  const showTimeline = async (name, viewport, isOpen) => {
    await acceptance.blur();
    for (const theme of ["night", "light"]) {
      await setTheme(theme);
      await expect(acceptance).toHaveAttribute("aria-expanded", String(isOpen));
      await expect(testChecks.locator("i.stage-rail").first()).toBeVisible();
      await checkDesign(`${name} ${theme}`);
      await picture(`${name}-${theme}`, viewport);
    }
    await setTheme("night");
  };
  const reopenQuest = async () => {
    await questRow("Login timeout fix").click();
    await expect(questRow("Login timeout fix")).toHaveAttribute("aria-expanded", "false");
    await questRow("Login timeout fix").click();
    await expect(questRow("Login timeout fix")).toHaveAttribute("aria-expanded", "true");
  };
  const timelinePictures = async (isOpen) => {
    const state = isOpen ? "check-open" : "check-closed";
    await showTimeline(`open-quest-${state}-desktop`, DESKTOP, isOpen);
    await page.setViewportSize(PHONE);
    await expect(crew).toHaveCount(0);
    if (isOpen) await acceptance.click();
    await showTimeline(`open-quest-${state}-phone`, PHONE, isOpen);
    await page.setViewportSize(DESKTOP);
    await expect(crew).toHaveCount(1);
    await tile.getByRole("button", { name: "New tile", exact: true }).click();
    await launcher.waitFor();
    await expect(map).toHaveAttribute("data-direction", "down");
    if (isOpen) await acceptance.click();
    const [narrowBuild, narrowReview, narrowTest] = [await box(stage("Build")), await box(stage("Review")), await box(stage("Test"))];
    assert.ok(narrowReview.y > narrowBuild.y && narrowReview.y === narrowTest.y && narrowTest.x > narrowReview.x, "a narrow tile runs the map top to bottom and branches across");
    await showTimeline(`open-quest-${state}-narrow`, DESKTOP, isOpen);
    await launcher.getByRole("button", { name: "Close tile", exact: true }).click();
    await expect(map).toHaveAttribute("data-direction", "across");
    await reopenQuest();
  };
  await timelinePictures(true);
  await timelinePictures(false);
  const withdraw = tile.getByRole("button", { name: "Withdraw approval", exact: true });
  await expect(withdraw).toHaveCount(1);
  await expect(tile).toContainText("Pi on OpenRouter");
  await expect(tile).toContainText("GLM 5.4");
  await withdraw.focus();
  await withdraw.press("Enter");
  await expect(withdraw).toHaveCount(0);
  assert.deepEqual(owner.approvals.map((card) => card.id), ["spend-checkout"]);

  const motion = () =>
    map.evaluate((node) => ({
      animated: [...node.querySelectorAll("img")].filter((image) => !image.currentSrc.endsWith(".png")).length,
      moving: [...node.querySelectorAll(".pip")].filter((pip) => getComputedStyle(pip).animationName !== "none").length,
      fading: [...node.querySelectorAll("i, .stage-line")].filter((piece) => parseFloat(getComputedStyle(piece).transitionDuration) > 0).length,
    }));
  await expect.poll(async () => (await motion()).animated, { message: "a working goblin acts out its work" }).toBe(1);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(motion, { message: "with reduced motion every goblin rests and nothing moves" }).toEqual({ animated: 0, moving: 0, fading: 0 });
  await page.emulateMedia({ reducedMotion: "no-preference" });

  await questRow("Checkout retry").click();
  await expect(questRow("Login timeout fix")).toHaveAttribute("aria-expanded", "false");
  const checkoutMap = tile.getByRole("group", { name: "Stages of Checkout retry", exact: true });
  const checkoutStage = (name) => checkoutMap.getByRole("button", { name: new RegExp(`^${name} `) });
  await expect(checkoutStage("Test").getByRole("img", { name: "failed", exact: true })).toBeVisible();
  const [checkoutBuild, checkoutTest] = [await box(checkoutStage("Build")), await box(checkoutStage("Test"))];
  assert.ok(checkoutTest.x > checkoutBuild.x && checkoutTest.y === checkoutBuild.y, "without a reported graph each stage follows the one before");
  await expect(tile.getByText("Standard checking", { exact: true })).toHaveCount(0);
  const gateCheck = tile.getByRole("group", { name: "Test checks", exact: true }).getByRole("button", { name: /^Project checks/ });
  await expect(gateCheck).toContainText("Run by the engine on commit 9b1d3e7");
  await expect(gateCheck).toContainText("failed");
  await gateCheck.click();
  await tile.getByText("cargo test checkout").first().waitFor();
  await tile.getByText("test checkout::retry_twice failed", { exact: true }).waitFor();
  await tile.getByText("local-default-v1", { exact: true }).waitFor();
  await checkoutStage("Plan").click();
  await tile.getByRole("group", { name: "Plan checks", exact: true }).getByText("Checks are not reported yet", { exact: true }).waitFor();
  await expect(checkoutStage("Plan").getByRole("img", { name: "Checks not reported", exact: true })).toBeAttached();
  await review("quest-not-reported");
  await expect(tile.getByText("Spending approval details unavailable", { exact: true })).toBeVisible();
  await expect(tile).not.toContainText("Pi on OpenRouter");
  await withdraw.click();
  await expect(withdraw).toHaveCount(0);
  assert.deepEqual(owner.approvals, []);

  await questRow("Show the retry banner").click();
  await tile.getByText("No stages yet", { exact: true }).waitFor();

  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(tile).toHaveCount(0);
  await crew.getByRole("button", { name: /^Write the release notes/ }).click();
  await expect(questRow("Write the release notes")).toHaveAttribute("aria-expanded", "true");
  await tile.getByText("No stages yet", { exact: true }).waitFor();

  assert.deepEqual(requests, [
    { path: "/v2/cards/spend-login/withdraw", body: {} },
    { path: "/v2/cards/spend-checkout/withdraw", body: {} },
  ], "only explicit withdrawals write");
  assert.deepEqual(errors, []);
  console.log(
    "Quests browser check passed against the fixture controller: launcher and crew open the tile, quests and rules grouped by project, waiting reasons, a roadmap that branches and runs across or down by width, a stage finishing that extends the line live, checks as a timeline hanging from the chosen stage with evidence set apart, checks not reported yet, keyboard, reduced motion, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "quests-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
