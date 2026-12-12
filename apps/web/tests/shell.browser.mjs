// Browser contract test for the application shell. Every controller response
// comes from the fixture controller: this validates the shell against the API
// contract it reads, not a live engine, provider or Herdr daemon.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { DONE_LOOP_MS } from "../src/ui/goblin-art.ts";
import { CEO_STEP, fixtureFor, WORKSHOP_OPENED_AT } from "./feature-driver.mjs";
import { createFixtureController, createSetup, isUnservedRoute, openSettingsSection, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";
import { contrastOverWall, failing } from "./wall-contrast.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const NIGHT_CANVAS = "rgb(16, 11, 54)";
const FOUND_AT = WORKSHOP_OPENED_AT + 6 * 60_000;
const LIGHT_CANVAS = "rgb(255, 248, 234)";
const GOLD = "rgb(255, 194, 51)";
const TOUCH_MESSAGE = "Tidy the login page on atlas.";

const fixture = createFixtureController();
const { requests, chats, tasks, question } = fixture;
// Nothing waits at first: the stock question is answered and no agent asks for permission.
fixture.permissions = [];
question.answer = { kind: "skip" };
// Turns start running and their journals are written by this test, row by row.
fixture.nextTurnState = "running";
fixture.isScriptingTurns = true;

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
// The fixture origin has no server behind it, so the offline worker cannot be fetched; tests/offline.browser.mjs covers it.
const openPage = async (controller, options = {}) => {
  const opened = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block", ...options });
  opened.on("pageerror", (error) => errors.push(error.message));
  opened.on("console", (message) => {
    if (message.type() !== "error") return;
    if (isUnservedRoute(message.location().url) || controller.failedOnPurpose.has(message.location().url)) return;
    errors.push(message.text());
  });
  await controller.install(opened);
  return opened;
};
const page = await openPage(fixture);

const crew = page.getByRole("complementary", { name: "Crew" });
const ceo = page.getByRole("region", { name: "CEO", exact: true });
const posts = (suffix) => requests.filter((request) => request.path.endsWith(suffix));
const setTheme = (theme, on = page) => on.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const hasNoLoadingLine = () => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim()));
const hasEveryImage = () => [...document.images].every((image) => image.complete);
const settle = async (on) => {
  await on.waitForFunction(hasNoLoadingLine);
  await on.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    // A hover that just ended is still fading: wait for it so a screenshot shows the resting state.
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await on.waitForFunction(hasEveryImage);
};

// Runs in the page: controls and headings that reach past the sides of the window.
function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

// One state in both themes at desktop and phone width: saved when a folder is given, checked against the design rules always.
const review = async (name, on = page) => {
  const sidebar = on.getByRole("complementary", { name: "Crew" });
  for (const theme of ["night", "light"]) {
    await setTheme(theme, on);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await on.setViewportSize(viewport);
      await expect(sidebar).toHaveCount(label === "phone" ? 0 : 1);
      await settle(on);
      const found = await on.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${label}: ${rule}`);
      assert.ok(await on.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${label}: no sideways scroll`);
      assert.deepEqual(await on.evaluate(outsideViewport), [], `${name} ${theme} ${label}: every control is on screen`);
      if (output) {
        await mkdir(output, { recursive: true });
        await on.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme("night", on);
  await on.setViewportSize(DESKTOP);
  await expect(sidebar).toHaveCount(1);
};

const row = (turn, seq, kind, text = null, data = {}, at = 0) => ({ seq, turn_id: turn.id, kind, text, data, created_at_ms: at });

const SCENE_SIZE = "1672x941";
const CHECKOUT_LINE = "The retry banner reads well. I am checking the charge path next.";
const LONG_CONVERSATION = [
  ["How are the login tests going?", "Pip found the cause: the session token refreshes after it has already expired, so the first request of a new session fails. The fix moves the refresh ahead of the expiry and keeps the old order for long sessions."],
  ["And the checkout work?", "Moss is reviewing the checkout retry. The banner reads well and the totals stay in place. Moss is checking the charge path next, and I will bring you the review when it is ready."],
  ["What should I look at first?", "Nothing needs you yet. When Moss finishes, the review will wait in the Command Center with its checks, the size of the change and its evidence. Until then the crew keeps working on its own."],
  ["Summarise the day so far.", "Two quests are under way on atlas. Login tests is fixing the refresh order and has one step left. Checkout review is reading the retry path. No check has failed and nothing has been merged."],
];
const LONG_CONVERSATION_END = LONG_CONVERSATION.at(-1)[1];

function addLongCeoConversation(target) {
  const chat = target.chats.find((candidate) => candidate.id === "ceo-chat");
  LONG_CONVERSATION.forEach(([asked, answer], index) => {
    const turn = { id: `ceo-long-${index}`, session_id: "api-cleanup", state: "completed", text: asked, created_at_ms: 10 + index, updated_at_ms: 10 + index };
    chat.turns.push(turn);
    target.turnEvents.set(turn.id, [row(turn, 1, "message", answer, {}, WORKSHOP_OPENED_AT + (index + 1) * 60_000)]);
  });
}

function addCheckoutReview(target) {
  const turn = { id: "moss-turn", session_id: "moss-session", state: "running", text: "Review the login fix.", created_at_ms: 5, updated_at_ms: 5 };
  const chat = { id: "moss-chat", name: "Moss", title: "Checkout review", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 5, updated_at_ms: 6, turns: [turn], takeovers: [] };
  target.chats.push(chat);
  target.tasks.push({
    id: "checkout-quest",
    project_id: "atlas",
    title: "Checkout review",
    state: "reviewing",
    worktree: null,
    worktree_project_id: "atlas-worktree",
    steps: [{ id: "review", kind: "review", state: "running", chat_id: chat.id }],
    repairs_used: 0,
    repairs_by_signature: {},
    freshness_restarts: 0,
    cleanup: "retained",
    created_at_ms: 5,
    updated_at_ms: 6,
  });
  target.turnEvents.set(turn.id, [row(turn, 1, "message", CHECKOUT_LINE), row(turn, 2, "tool_start", null, { id: "m", name: "Read src/checkout/retry.rs" }, 1000)]);
}

// Where one region sits against another: to its right on the same row, below it in the same column, or neither.
const placement = async (subject, anchor) => {
  const [box, against] = [await subject.boundingBox(), await anchor.boundingBox()];
  if (!box || !against) return "missing";
  if (box.x >= against.x + against.width - 1 && Math.abs(box.y - against.y) < 2) return "right";
  if (box.y >= against.y + against.height - 1 && Math.abs(box.x - against.x) < 2) return "below";
  return "elsewhere";
};

async function checkStreaming(page, fixture, reducedMotion) {
  const ceoChat = fixture.chats.find((chat) => chat.id === "ceo-chat");
  const ceo = page.getByRole("region", { name: "CEO", exact: true });
  const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
  const posts = (suffix) => fixture.requests.filter((request) => request.path.endsWith(suffix));
  const checkActivity = async (line, activity, label) => {
    const goblin = line.getByRole("img", { name: label, exact: true });
    await expect(line).toHaveText(label);
    await expect(goblin).toBeVisible();
    await expect(goblin).toHaveAttribute("data-activity", activity);
    if (reducedMotion === "reduce") {
      await expect(goblin.locator("svg")).toHaveAttribute("viewBox", "0 0 16 16");
      assert.equal(await line.evaluate((node) => node.getAnimations({ subtree: true }).length), 0);
    } else {
      await line.page().waitForFunction((sprite) => sprite.getAnimations({ subtree: true }).length === 1, await goblin.elementHandle(), { timeout: 5000 });
    }
  };

  // A streaming CEO turn that finishes.
  await expect(page.getByRole("button", { name: /Open CEO|CEO, conversation/ })).toHaveCount(0);
  await heroField.fill("Fix the failing login tests on atlas.");
  await page.keyboard.press("Enter");
  await ceo.getByText("Fix the failing login tests on atlas.").waitFor();
  assert.deepEqual(posts("/chats/ceo-chat/queue").map((request) => request.body.text), ["Fix the failing login tests on atlas."]);
  const ceoTurn = ceoChat.turns.at(-1);
  assert.equal(ceoTurn.state, "running");
  const working = ceo.getByRole("status").filter({ hasText: "Working" });
  await working.waitFor();
  const dockField = ceo.getByRole("textbox", { name: /^Tell the CEO/ });
  await expect(dockField).toHaveValue("");
  const ceoJournal = [row(ceoTurn, 1, "text_delta", "On it. Pip has the fix ")];
  fixture.turnEvents.set(ceoTurn.id, ceoJournal);
  await ceo.getByText("On it. Pip has the fix", { exact: true }).waitFor();
  await checkActivity(working, "thinking", "Working");
  ceoJournal.push(
    row(ceoTurn, 2, "text_delta", "and Moss will check the patch."),
    row(ceoTurn, 3, "tool_start", null, { id: "t1", name: "Read" }, 1000),
    row(ceoTurn, 4, "tool_end", null, { id: "t1" }, 1800),
    row(ceoTurn, 5, "tool_start", null, { id: "t2", name: "mcp__github__search_issues" }, 2000),
  );
  await ceo.getByText("On it. Pip has the fix and Moss will check the patch.", { exact: true }).waitFor();
  await ceo.getByText("0.8s", { exact: true }).waitFor();
  await ceo.getByText("Search issues", { exact: true }).waitFor();
  await expect(working).toBeVisible();
  await checkActivity(working, "searching", "Working");
  await page.mouse.move(0, 0);
  await review(`ceo-streaming-${reducedMotion}`, page);
  const slashMenu = ceo.getByRole("listbox", { name: "Skills and commands", exact: true });
  await dockField.fill("/");
  await expect(dockField).toHaveAttribute("aria-expanded", "false");
  ceoJournal.push(row(ceoTurn, 6, "available_commands", null, { commands: [{ name: "review", description: "Check the current changes", input_hint: "path" }, { name: "compact", description: "Free up context" }] }));
  await expect(slashMenu.getByRole("option")).toHaveText([/^\/review\s*Check the current changes$/, /^\/compact\s*Free up context$/]);
  await expect(dockField).toHaveAttribute("aria-expanded", "true");
  await page.mouse.move(0, 0);
  await review(`slash-menu-${reducedMotion}`, page);
  await dockField.fill("/comp");
  await expect(slashMenu.getByRole("option")).toHaveCount(1);
  await dockField.press("Enter");
  await expect(dockField).toHaveValue("/compact ");
  await expect(slashMenu).toHaveCount(0);
  await dockField.fill("/");
  await dockField.press("ArrowDown");
  await expect(slashMenu.getByRole("option", { selected: true })).toContainText("/compact");
  await dockField.press("Escape");
  await expect(slashMenu).toHaveCount(0);
  await expect(dockField).toHaveValue("/");
  await dockField.fill("");
  assert.equal(posts("/queue").length, 1, "picking a command sends nothing");
  assert.equal(posts("/cancel").length, 0, "Escape on the menu stops nothing");
  ceoJournal.push(
    row(ceoTurn, 7, "tool_end", null, { id: "t2" }, 2400),
    row(ceoTurn, 8, "tool_start", null, { id: "t3", name: "Bash" }, 2500),
    row(ceoTurn, 9, "tool_end", null, { id: "t3" }, 5900),
    row(ceoTurn, 10, "thought_chunk", "A kind this build does not know."),
    row(ceoTurn, 11, "message", "Pip found the cause: the session token refreshes after it has already expired.", {}, FOUND_AT),
  );
  const feet = ceo.locator("[data-feature='message-foot']");
  await expect(feet, "the turn that runs has no foot; the finished one before it has").toHaveCount(1);
  ceoTurn.state = "completed";
  await ceo.getByText("Pip found the cause: the session token refreshes after it has already expired.", { exact: true }).waitFor();
  await working.waitFor({ state: "hidden" });
  await expect(feet, "one foot per finished message, not one per tool row").toHaveCount(2);
  await expect(feet.last().locator("time")).toHaveAttribute("datetime", new Date(FOUND_AT).toISOString());
  await expect(feet.last().getByRole("img", { name: "CEO", exact: true })).toBeVisible();
  await expect(feet.last().getByRole("button", { name: "Copy", exact: true })).toBeVisible();
  assert.doesNotMatch(await feet.last().innerText(), /[·•]/, "the foot has no dot or bullet separators");
  // A settled turn folds its finished actions to one line with their count, and an unknown event kind stays visible by name.
  await ceo.getByRole("button", { name: "3 actions", exact: true }).click();
  await ceo.getByText("3.4s", { exact: true }).waitFor();
  await ceo.getByText("Thought chunk").waitFor();
  await ceo.getByText("GitHub", { exact: true }).waitFor();
  assert.equal(posts("/queue").length, 1, "a turn is sent once");

  const atWork = fixtureFor("ceo-working");
  const workPage = await openPage(atWork, { reducedMotion });
  await workPage.goto(origin);
  await expect(workPage.getByRole("heading", { name: "What are we building?" })).toHaveCount(0);
  await expect(workPage.getByRole("button", { name: /Open CEO|CEO, conversation/ })).toHaveCount(0);
  const workingCeo = workPage.getByRole("region", { name: "CEO", exact: true });
  const reportedStep = workingCeo.getByRole("status").filter({ hasText: CEO_STEP });
  await reportedStep.waitFor();
  await checkActivity(reportedStep, "reading", CEO_STEP);
  await expect(workingCeo.getByText("tests/login.rs", { exact: true })).toBeVisible();
  if (reducedMotion === "reduce") assert.equal(await workingCeo.evaluate((node) => node.getAnimations({ subtree: true }).length), 0);
  await expect(workingCeo.getByRole("status").filter({ hasText: /^Working$/ }), "the engine's step replaces the plain word").toHaveCount(0);
  await expect(workingCeo.locator("[data-feature='message-foot']"), "only the finished message has a foot while a turn runs").toHaveCount(1);
  const workingTurn = atWork.chats.find((chat) => chat.id === "ceo-chat").turns.at(-1);
  atWork.turnEvents.get(workingTurn.id).push(row(workingTurn, 3, "message", "Pip has the fix.", {}, FOUND_AT));
  workingTurn.state = "completed";
  await workingCeo.getByText("Pip has the fix.", { exact: true }).waitFor();
  await expect(workingCeo.locator("[data-feature='working-line']"), "no working line once the CEO's turn ends").toHaveCount(0);
  await expect(workingCeo.locator("[data-activity]"), "no working goblin once the CEO's turn ends").toHaveCount(0);
  await expect.poll(() => workingCeo.evaluate((node) => node.getAnimations({ subtree: true }).length), { message: "nothing keeps moving in the CEO's chat when no turn runs" }).toBe(0);
  await expect(workingCeo.locator("[data-feature='message-foot']")).toHaveCount(2);
  await workPage.close();

  const rowsFixture = fixtureFor("crew");
  const rowsTurn = rowsFixture.chats.find((chat) => chat.id === "pip-chat").turns.at(-1);
  const THOUGHT = "The refresh has to move ahead of the expiry.";
  rowsFixture.turnEvents.set(rowsTurn.id, [
    row(rowsTurn, 1, "thought_delta", "The refresh has to move ", {}, 1000),
    row(rowsTurn, 2, "thought_delta", "ahead of the expiry.", {}, 4000),
    row(rowsTurn, 3, "tool_start", null, { id: "edit", kind: "edit", name: "Edit src/auth/session.rs" }, 4000),
    row(rowsTurn, 4, "tool_end", null, { id: "edit", content: [{ type: "diff", path: "src/auth/session.rs", old_text: "let refresh_at = token.expiry();\n", new_text: "let refresh_at = token.expiry().saturating_sub(60);\ntracing::debug!(refresh_at);\n" }] }, 4900),
    row(rowsTurn, 5, "tool_start", null, { id: "issues", name: "mcp__github__search_issues" }, 5000),
    row(rowsTurn, 6, "tool_end", null, { id: "issues", content: [{ type: "text", text: "2 open issues mention the refresh" }] }, 5600),
    row(rowsTurn, 7, "tool_start", null, { id: "suite", name: "Run cargo test login" }, 6000),
  ]);
  const rowsPage = await openPage(rowsFixture, { reducedMotion });
  await rowsPage.goto(origin);
  await rowsPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Login tests/ }).click();
  const rowsTile = rowsPage.getByRole("region", { name: "Login tests", exact: true });
  const thoughtFold = rowsTile.getByRole("button", { name: "Thought 3.0s", exact: true });
  await thoughtFold.waitFor();
  await expect(thoughtFold, "thinking is one folded line with its duration").toHaveAttribute("aria-expanded", "false");
  await expect(rowsTile.getByText(THOUGHT, { exact: true })).toHaveCount(0);
  const editRow = rowsTile.getByRole("button", { name: /^Edit\s*src\/auth\/session\.rs/ });
  await expect(editRow, "an edit says how much it changed on its row").toContainText("+2");
  await expect(editRow).toContainText("-1");
  const editDiff = rowsTile.getByRole("figure", { name: "Changes to src/auth/session.rs", exact: true });
  await expect(editDiff).toHaveCount(0);
  const connectorRow = rowsTile.getByRole("button", { name: /^GitHub\s*Search issues/ });
  const connectorLogo = await connectorRow.locator("span[aria-hidden='true']").first().evaluate((mark) => ({ mask: mark.style.maskImage, width: mark.getBoundingClientRect().width }));
  const githubDrawing = /d=["']([^"']{24})/.exec(readFileSync(new URL("../src/design-system/art/providers/github.svg", import.meta.url), "utf8"))[1];
  assert.ok(connectorLogo.mask.includes(githubDrawing.replaceAll(" ", "%20")), "a connector's call wears that connector's logo");
  assert.ok(connectorLogo.width >= 16, "the logo is drawn at icon size");
  await expect(rowsTile.getByRole("button", { name: /^Run\s*cargo test login/ }), "a call that reported nothing is a row, not a control").toHaveCount(0);
  await expect(rowsTile.getByText("cargo test login", { exact: true })).toBeVisible();
  await checkActivity(rowsTile.locator('[data-feature="working-line"]'), "running", "Working");
  if (reducedMotion === "reduce") {
    await expect(editRow).toHaveCSS("transition-duration", "0s");
    await expect(connectorRow).toHaveCSS("transition-duration", "0s");
    await expect(rowsTile.getByRole("img", { name: "working", exact: true }).last()).toBeVisible();
    assert.equal(await rowsTile.evaluate((node) => node.getAnimations({ subtree: true }).length), 0);
  }
  await rowsPage.mouse.move(0, 0);
  await review(`chat-rows-folded-${reducedMotion}`, rowsPage);
  await thoughtFold.click();
  await expect(thoughtFold).toHaveAttribute("aria-expanded", "true");
  await expect(rowsTile.getByText(THOUGHT, { exact: true })).toBeVisible();
  await editRow.click();
  await expect(editDiff.locator("pre > span")).toHaveText(["- let refresh_at = token.expiry();", "+ let refresh_at = token.expiry().saturating_sub(60);", "+ tracing::debug!(refresh_at);"]);
  const [removedTone, addedTone] = await editDiff.locator("pre > span").evaluateAll((lines) => [lines[0], lines[1]].map((line) => getComputedStyle(line).backgroundColor));
  assert.notEqual(removedTone, addedTone, "a removed line and an added line are told apart by their own tones");
  await connectorRow.click();
  await expect(rowsTile.getByText("2 open issues mention the refresh", { exact: true })).toBeVisible();
  await rowsPage.mouse.move(0, 0);
  await review(`chat-rows-open-${reducedMotion}`, rowsPage);
  await rowsPage.close();
}

try {
  const setup = createFixtureController();
  setup.permissions = [];
  setup.question.answer = { kind: "skip" };
  setup.projects.length = 0;
  const offered = (id, name, changes = {}) => ({ id, name, version: "1.0.3", state: "not_installed", installable: true, unavailable_reason: null, reason: null, ...changes });
  const REGISTRY_NAMES = [["agoragentic-acp", "Agoragentic"], ["amp-acp", "Amp"], ["antigravity-acp", "Google Antigravity"], ["auggie", "Auggie CLI"], ["autohand", "Autohand Code"], ["bob", "Bob"], ["cline", "Cline"], ["codebuddy-code", "Codebuddy Code"], ["cortex-code", "Cortex Code"], ["corust-agent", "Corust Agent"], ["crow-cli", "crow-cli"], ["cursor", "Cursor"], ["deepagents", "DeepAgents"], ["devin", "Devin"], ["dimcode", "DimCode"], ["dirac", "Dirac"], ["factory-droid", "Factory Droid"], ["fast-agent", "fast-agent"], ["gemini", "Gemini CLI"], ["github-copilot-cli", "GitHub Copilot"], ["gitlab-duo", "GitLab Duo"], ["glm-acp-agent", "GLM Agent"], ["grok-build", "Grok Build"], ["harn", "Harn"], ["junie", "Junie"], ["kilo", "Kilo"], ["kimchi", "Kimchi"], ["kimi-code", "Kimi Code"], ["kiro", "Kiro CLI"], ["minimax-code", "MiniMax Code"], ["minion-code", "Minion Code"], ["mistral-vibe", "Mistral Vibe"], ["muse-code", "Muse Code"], ["nova", "Nova"], ["poolside", "Poolside"], ["qoder", "Qoder CLI"], ["qwen-code", "Qwen Code"], ["sigit", "siGit Code"], ["stakpak", "Stakpak"], ["vtcode", "VT Code"]];
  setup.agents = {
    agents: [
      { id: "claude-acp", name: "Claude Agent", version: "2.1.228", state: "ready", reason: null, sign_in: null },
      { id: "codex-acp", name: "Codex", version: "0.147.0", state: "needs_sign_in", reason: null, sign_in: null },
    ],
    available: [
      ...REGISTRY_NAMES.map(([id, name]) => offered(id, name)),
      offered("opencode", "OpenCode"),
      offered("opencode-v2", "OpenCode (legacy ID)"),
      offered("kimi", "Kimi CLI (Legacy)"),
      offered("goose", "goose", { installable: false, unavailable_reason: "its archive has no published SHA-256 to pin it" }),
      offered("pi-acp", "pi ACP"),
    ],
  };
  setup.answerSignIn = () => ({ sign_in: { outcome: "not_signed_in", method_id: null, session_id: null } });
  const setupPage = await openPage(setup);
  const setupPosts = (suffix) => setup.requests.filter((request) => request.path.endsWith(suffix));
  const agentsCard = setupPage.locator('[data-feature="first-run-agents"]');
  const projectsCard = setupPage.locator('[data-feature="first-run-projects"]');
  const press = (name, on = setupPage) => on.getByRole("button", { name, exact: true }).click();
  const fits = async (card, name) => {
    for (const viewport of [DESKTOP, { width: 1280, height: 640 }, PHONE]) {
      await setupPage.setViewportSize(viewport);
      await expect(setupPage.getByRole("complementary", { name: "Crew" })).toHaveCount(viewport === PHONE ? 0 : 1);
      const [box, way] = [await card.boundingBox(), await card.getByRole("button", { name, exact: true }).boundingBox()];
      assert.ok(box.y >= 0 && box.y + box.height <= viewport.height - 8, `the card ends at ${box.y + box.height} in a window ${viewport.height} high`);
      assert.ok(way.y >= 0 && way.y + way.height <= viewport.height, `${name} stays in view at ${viewport.width} by ${viewport.height}`);
    }
    await setupPage.setViewportSize(DESKTOP);
  };
  await setupPage.goto(origin);
  await setupPage.getByRole("heading", { name: "Welcome to the workshop", exact: true }).waitFor();
  await setupPage.getByText("First, your agents", { exact: true }).waitFor();
  await expect(agentsCard.locator("[data-mark]")).toHaveCount(3);
  assert.deepEqual(await agentsCard.locator("[data-mark]").evaluateAll((marks) => marks.map((mark) => mark.dataset.mark)), ["claude-acp", "codex-acp", "pi-acp"], "each main agent wears its own logo");
  await expect(agentsCard).toContainText(/Claude Code.*Codex.*Pi/s);
  await expect(agentsCard.getByText(/Claude Agent|pi ACP|SHA-256|registry|archive/)).toHaveCount(0);
  await expect(agentsCard.getByText("goose", { exact: true })).toHaveCount(0);
  await expect(agentsCard.getByRole("button", { name: "Continue", exact: true })).toHaveAttribute("data-keycap", "");
  await expect(setupPage.getByRole("textbox")).toHaveCount(0);
  assert.equal(setup.requests.length, 0, "the first run reads before the owner presses anything");
  await setupPage.mouse.move(0, 0);
  await review("first-run-agents", setupPage);

  const moreRow = agentsCard.getByRole("button", { name: /^More agents/ });
  await expect(moreRow).toContainText("41");
  await moreRow.click();
  const search = agentsCard.getByRole("textbox", { name: "Search agents", exact: true });
  await expect(search).toBeFocused();
  await expect(agentsCard.getByRole("button", { name: /^Install / })).toHaveCount(41);
  await expect(agentsCard.getByText(/\(legacy/i)).toHaveCount(0);
  await fits(agentsCard, "Continue");
  await setupPage.mouse.move(0, 0);
  await review("first-run-more", setupPage);
  await search.press("Escape");
  await expect(moreRow, "Escape goes back to the row that opened the rest").toBeFocused();
  await moreRow.press("Enter");
  await search.fill("open");
  await expect(agentsCard.getByRole("button", { name: /^Install / })).toHaveCount(1);
  await press("Back", agentsCard);
  await moreRow.click();
  await search.fill("open");
  await press("Install OpenCode", agentsCard);
  await agentsCard.getByText("installed, not checked yet", { exact: true }).waitFor();
  await expect(search, "an installed agent is shown on the card itself").toHaveCount(0);
  await press("Sign in Codex", agentsCard);
  await expect.poll(() => setupPosts("/agents/codex-acp/sign-in").length).toBe(1);
  assert.equal(setupPosts("/agents/opencode/install").length, 1, "an install is sent once");
  await press("Continue", agentsCard);

  await setupPage.getByText("Next, your projects", { exact: true }).waitFor();
  await projectsCard.getByText("Is this your projects folder?", { exact: true }).waitFor();
  await expect(projectsCard.getByText("C:\\dev", { exact: true })).toBeVisible();
  await expect(setupPage.getByRole("textbox")).toHaveCount(0);
  await expect(projectsCard.getByRole("button", { name: "Yes", exact: true }), "one key press accepts the folder").toBeFocused();
  await setupPage.mouse.move(0, 0);
  await review("first-run-folder", setupPage);

  await press("Choose another", projectsCard);
  const folderBrowser = projectsCard.locator('[data-feature="first-run-browse"]');
  const folderField = folderBrowser.getByRole("textbox", { name: "Folder path", exact: true });
  await folderBrowser.getByRole("button", { name: "atlas", exact: false }).first().waitFor();
  await fits(projectsCard, "Use folder");
  await setupPage.mouse.move(0, 0);
  await review("first-run-browse", setupPage);
  await press("Up one folder", folderBrowser);
  await expect(folderBrowser.getByText("C:\\", { exact: true })).toBeVisible();
  await expect(folderBrowser.getByRole("button", { name: "Up one folder", exact: true })).toBeDisabled();
  await folderBrowser.getByRole("button", { name: "empty", exact: true }).press("Enter");
  await folderBrowser.getByText("No folders here", { exact: true }).waitFor();
  await press("Home", folderBrowser);
  await expect(folderBrowser.getByText("C:\\Users\\dana", { exact: true })).toBeVisible();
  await folderField.fill("C:\\gone");
  await folderField.press("Enter");
  await folderBrowser.getByText("Folder not found", { exact: true }).waitFor();
  await expect(projectsCard.getByRole("button", { name: "Use folder", exact: true })).toBeDisabled();
  await folderField.fill("c:\\DEV");
  await setupPage.getByRole("button", { name: "New tile", exact: true }).click();
  const setupCeo = setupPage.getByRole("region", { name: "CEO", exact: true });
  await expect(setupCeo.getByRole("textbox", { name: "Folder path", exact: true }), "the card keeps its place when it moves beside a tile").toHaveValue("c:\\DEV");
  await setupPage.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Close tile", exact: true }).click();
  await folderField.press("Enter");
  await expect(folderBrowser.getByText("C:\\dev", { exact: true })).toBeVisible();
  await press("Use folder", projectsCard);

  const choices = projectsCard.getByRole("checkbox");
  await expect(choices).toHaveText(["atlas", "shop-api", "old-site"]);
  assert.deepEqual(await choices.evaluateAll((boxes) => boxes.map((box) => box.getAttribute("aria-checked"))), ["true", "true", "false"], "the recently changed ones are ticked");
  await expect(setupPage.getByText("/mnt/", { exact: false })).toHaveCount(0);
  await setupPage.mouse.move(0, 0);
  await review("first-run-repositories", setupPage);
  await choices.nth(1).press("Space");
  await expect(projectsCard.getByRole("button", { name: "Add 1 project", exact: true })).toBeEnabled();
  await choices.nth(1).press("Space");
  setup.projectRegisterError = "project identity already refers to another registration";
  await press("Add 2 projects", projectsCard);
  await projectsCard.getByText("Could not add atlas", { exact: true }).waitFor();
  await expect(projectsCard.getByText(setup.projectRegisterError)).toHaveCount(0);
  setup.projectRegisterError = null;
  await press("Add 2 projects", projectsCard);

  const choice = projectsCard.getByRole("radiogroup", { name: "CEO's project", exact: true });
  await expect(choice.getByRole("radio")).toHaveText(["atlas", "shop-api"]);
  await expect(choice.getByRole("radio", { name: "atlas" }), "the first ticked project is the CEO's").toHaveAttribute("aria-checked", "true");
  const registrations = setupPosts("/projects").map((request) => request.body);
  assert.equal(registrations[1].id, registrations[0].id, "a retried folder names the same project");
  assert.deepEqual(registrations.slice(1).map(({ name, cwd }) => ({ name, cwd })), [{ name: "atlas", cwd: "/mnt/c/dev/atlas" }, { name: "shop-api", cwd: "/mnt/c/dev/shop-api" }]);
  const registered = registrations[1];
  await press("Add more", projectsCard);
  await expect(choices, "only what is not a project yet is offered again").toHaveText(["old-site"]);
  await press("Back", projectsCard);
  await projectsCard.getByText("Is this your projects folder?", { exact: true }).waitFor();
  await press("Back", projectsCard);
  await choice.waitFor();
  await setupPage.mouse.move(0, 0);
  await review("first-run-projects", setupPage);
  await press("Continue", projectsCard);

  await setupPage.getByText("Last, who runs your CEO", { exact: true }).waitFor();
  const runners = setupPage.getByRole("radiogroup", { name: "Who runs your CEO", exact: true });
  await expect(runners.getByRole("radio")).toHaveText(["Claude Code"]);
  await expect(runners.getByRole("radio", { checked: true })).toHaveCount(0);
  const start = setupPage.getByRole("button", { name: "Start", exact: true });
  await expect(start).toBeDisabled();
  await runners.getByRole("radio", { name: "Claude Code", exact: true }).click();
  await expect(start).toBeEnabled();
  await setupPage.mouse.move(0, 0);
  await review("first-run-ceo", setupPage);
  setup.ceoStartError = "the CEO's agent did not answer";
  await start.click();
  await setupPage.getByText("Set up, not started", { exact: true }).waitFor();
  await setupPage.getByText("the CEO's agent did not answer", { exact: true }).waitFor();
  await expect(setupPage.getByRole("textbox", { name: /^Tell the CEO/ })).toHaveCount(0);
  setup.ceoStartError = null;
  await start.click();
  await setupPage.getByRole("dialog", { name: "Tour" }).getByRole("button", { name: "End tour" }).click();
  await setupCeo.getByRole("textbox", { name: /^Tell the CEO/ }).waitFor();
  await expect(setupPage.getByText("Last, who runs your CEO", { exact: true })).toHaveCount(0);
  assert.deepEqual(setupPosts("/portfolio/ceo/setup").map((request) => request.body), [{ project_id: registered.id, profile_id: "claude-acp" }]);
  assert.equal(setupPosts("/portfolio/ceo/start").length, 2, "the CEO is started again only when the owner presses Start again");
  await setupPage.close();

  const bare = createFixtureController();
  bare.permissions = [];
  bare.question.answer = { kind: "skip" };
  bare.projects.length = 0;
  bare.agents = { agents: [], available: [] };
  bare.folders.places.suggested = null;
  const barePage = await openPage(bare);
  const barePosts = (suffix) => bare.requests.filter((request) => request.path.endsWith(suffix));
  const bareCard = barePage.locator('[data-feature="first-run-projects"]');
  await barePage.goto(origin);
  await barePage.getByText("No agents found", { exact: true }).waitFor();
  await expect(barePage.getByRole("button", { name: "Continue", exact: true }), "setup goes on with no agent, without calling it the next step").not.toHaveAttribute("data-keycap", "");
  await barePage.getByRole("button", { name: "Continue", exact: true }).click();
  await bareCard.getByText("No projects folder yet", { exact: true }).waitFor();
  await expect(bareCard.getByText("C:\\Users\\dana\\Projects", { exact: true })).toBeVisible();
  await barePage.mouse.move(0, 0);
  await review("first-run-no-folder", barePage);
  await bareCard.getByRole("button", { name: "Create Projects", exact: true }).press("Enter");
  const projectName = bareCard.getByRole("textbox", { name: "Project name", exact: true });
  await expect(projectName).toBeFocused();
  assert.equal(barePosts("/project-folders/default").length, 1, "one press makes the folder");
  await barePage.mouse.move(0, 0);
  await review("first-run-empty", barePage);
  await projectName.fill("my/shop");
  await projectName.press("Enter");
  await bareCard.getByText("That name cannot be used", { exact: true }).waitFor();
  assert.equal(barePosts("/project-folders/start").length, 0, "a name that is a path is not sent");
  await projectName.fill("shop");
  await projectName.press("Enter");
  await expect(bareCard.getByRole("radio", { name: "shop" })).toHaveAttribute("aria-checked", "true");
  assert.deepEqual(barePosts("/project-folders/start").map((request) => request.body), [{ folder: "/mnt/c/Users/dana/Projects", name: "shop" }]);
  assert.deepEqual(barePosts("/projects").map((request) => request.body.cwd), ["/mnt/c/Users/dana/Projects/shop"]);
  await barePage.close();

  const machine = createFixtureController();
  machine.permissions = [];
  machine.question.answer = { kind: "skip" };
  machine.projects.length = 0;
  machine.agents = { agents: [], available: [] };
  machine.setup = createSetup();
  const REFUSED = "the administrator password was not given, so nothing was installed";
  machine.setup.outcomes.push({ outcome: "refused", reason: REFUSED });
  const machinePage = await openPage(machine);
  const machinePresses = () => machine.requests.filter((request) => request.path === "/v2/setup/prepare");
  const partsPresses = () => machine.requests.filter((request) => request.path === "/v2/setup/parts");
  const machineCard = machinePage.locator('[data-feature="first-run-machine"]');
  await machinePage.goto(origin);
  await machineCard.getByText("This computer", { exact: true }).waitFor();
  await expect(machineCard.getByRole("img", { name: "7 of 9 ready", exact: true }), "an optional program no step prepares is not counted").toBeVisible();
  await expect(machineCard.getByText(/^(Bubblewrap|pasta|Browser)$/)).toHaveText(["Bubblewrap", "pasta", "Browser"]);
  await expect(machineCard.getByText(/Browser previews are unavailable without a working Bubblewrap sandbox/)).toBeVisible();
  await expect(machineCard.getByRole("button", { name: "Download" })).toHaveCount(0);
  await expect(machineCard.getByText("Git", { exact: true }), "a program that is ready is a lit block, not a row").toHaveCount(0);
  const install = machineCard.getByRole("button", { name: "Install", exact: true });
  await expect(install).toHaveAttribute("data-keycap", "");
  await expect(machineCard.getByRole("button", { name: "Continue", exact: true })).not.toHaveAttribute("data-keycap", "");
  assert.equal(machinePresses().length, 0, "looking installs nothing");
  await machinePage.mouse.move(0, 0);
  await review("first-run-machine", machinePage);
  await install.click();
  await machineCard.getByText(`Not installed: ${REFUSED}`, { exact: true }).waitFor();
  await expect(install, "a refused password can be given again").toBeEnabled();
  let release;
  machine.setup.gate = new Promise((resolve) => {
    release = resolve;
  });
  await install.click();
  await expect(machineCard.getByRole("status")).toHaveText("Installing");
  await expect(machineCard.getByText(`Not installed: ${REFUSED}`, { exact: true })).toHaveCount(0);
  await expect(install, "an install in flight is not sent twice").toBeDisabled();
  await machinePage.mouse.move(0, 0);
  await review("first-run-machine-installing", machinePage);
  let releaseRead;
  machine.setup.readGate = new Promise((resolve) => {
    releaseRead = resolve;
  });
  const machineReads = () => machine.setup.reads;
  const readsBefore = machineReads();
  release();
  await expect.poll(machineReads, { message: "an install that ends reads the setup again" }).toBeGreaterThan(readsBefore);
  await expect(machineCard.getByRole("status")).toHaveText("Installing");
  await expect(install, "until the fresh setup shows, the old Install cannot be pressed again").toBeDisabled();
  assert.equal(machinePresses().length, 2, "no press goes out while the setup is read again");
  machine.setup.readGate = null;
  releaseRead();
  await expect(install).toHaveCount(0);
  await expect(machineCard.getByRole("img", { name: "9 of 10 ready", exact: true })).toBeVisible();
  await expect(machineCard.getByText("Install the pinned browser in Setup", { exact: true })).toBeVisible();
  const download = machineCard.getByRole("button", { name: "Download", exact: true });
  await expect(download).toBeEnabled();
  assert.equal(partsPresses().length, 0, "installing system packages never downloads the browser");
  await review("first-run-machine-browser", machinePage);
  await download.click();
  await expect(machineCard.getByText("ready, 1.2.3", { exact: true })).toBeVisible();
  await expect(machineCard.getByRole("img", { name: "10 of 10 ready", exact: true })).toBeVisible();
  await expect(download).toHaveCount(0);
  await expect(machineCard.getByText("Open Code Goblins again", { exact: true })).toHaveCount(0);
  assert.equal(partsPresses().length, 1, "the browser uses the owner download once");
  await expect(machineCard.getByText(/^(Bubblewrap|pasta)$/)).toHaveCount(0);
  await expect(machineCard.getByRole("status"), "the status line stays, empty, once the install ends").toHaveText("");
  assert.equal(machinePresses().length, 2, "each press sends the install once");
  const goOn = machineCard.getByRole("button", { name: "Continue", exact: true });
  await expect(goOn, "with nothing planned, going on is the next step").toHaveAttribute("data-keycap", "");
  await expect(goOn, "an install that ends hands focus to going on").toBeFocused();
  await goOn.click();
  await machinePage.getByText("First, your agents", { exact: true }).waitFor();

  const herdr = machine.setup.dependencies.find((dependency) => dependency.id === "herdr_core");
  Object.assign(herdr, { version: "0.1.20", is_current: false, detail: "requires 0.1.23; it answered, but got version 0.1.20" });
  machine.setup.preparation = [{ id: "parts", title: "Update Herdr Core", prepares: ["herdr_core"], needs_administrator: false, by_hand: null }];
  const SHA_REFUSED = "Herdr Core was not installed: the download does not match its pinned SHA-256";
  machine.setup.partsOutcomes.push({ outcome: "failed", reason: SHA_REFUSED });
  await machinePage.reload();
  await machineCard.getByText("Update Herdr Core", { exact: true }).waitFor();
  await expect(machineCard.getByText("out of date, 0.1.20", { exact: true })).toBeVisible();
  await expect(machineCard.getByText("ready, 1.2.3", { exact: true })).toBeVisible();
  const update = machineCard.getByRole("button", { name: "Update", exact: true });
  await expect(update).toHaveAttribute("data-keycap", "");
  await expect(machineCard.getByRole("button", { name: "Install", exact: true }), "no administrator press for Herdr Core").toHaveCount(0);
  await machinePage.mouse.move(0, 0);
  await review("first-run-machine-herdr", machinePage);
  await update.click();
  await machineCard.getByText(`Not installed: ${SHA_REFUSED}`, { exact: true }).waitFor();
  await expect(update, "a refused download can be pressed again").toBeEnabled();
  let releaseParts;
  machine.setup.gate = new Promise((resolve) => {
    releaseParts = resolve;
  });
  await update.click();
  await expect(machineCard.getByRole("status")).toHaveText("Downloading, checking its SHA-256 and installing");
  await expect(update, "a download in flight is not sent twice").toBeDisabled();
  machine.setup.gate = null;
  releaseParts();
  await machineCard.getByText("Open Code Goblins again", { exact: true }).waitFor();
  await expect(machineCard.getByText(/close Code Goblins and open it again/)).toBeVisible();
  await expect(update).toHaveCount(0);
  const [browserPress, refusedPress, secondPress] = partsPresses().map((request) => request.body.operation_id);
  assert.equal(partsPresses().length, 3, "each press sends the download once");
  assert.notEqual(browserPress, refusedPress);
  assert.notEqual(refusedPress, secondPress, "a press after a plain refusal is a new operation");
  await machineCard.getByRole("button", { name: "Continue", exact: true }).click();
  await machinePage.getByText("First, your agents", { exact: true }).waitFor();
  assert.equal(machinePresses().length, 2, "Herdr Core is never pressed for through the administrator install");

  Object.assign(herdr, { installed: null });
  const preview = machine.setup.dependencies.find((dependency) => dependency.id === "browser");
  Object.assign(preview, { found: false, version: null, installed: null, is_current: null, detail: "The browser digest does not match the pinned release" });
  machine.setup.preparation = [{ id: "parts", title: "Install Herdr Core and the browser", prepares: ["herdr_core", "browser"], needs_administrator: false, by_hand: null }];
  await machinePage.reload();
  await expect(machineCard.getByText("Install Herdr Core and the browser", { exact: true })).toBeVisible();
  await expect(machineCard.getByText("The browser digest does not match the pinned release", { exact: true })).toBeVisible();
  await review("first-run-machine-parts", machinePage);
  await download.click();
  await expect(machineCard.getByText("Open Code Goblins again", { exact: true })).toBeVisible();
  await expect(machineCard.getByText("ready, 1.2.3", { exact: true })).toBeVisible();
  await expect(download).toHaveCount(0);
  assert.equal(partsPresses().length, 4, "one press downloads both parts");
  assert.equal(machinePresses().length, 2, "neither part uses the package manager");

  machine.setup.isRefused = true;
  const refusedReads = machine.setup.reads;
  await machinePage.reload();
  await expect.poll(() => machine.setup.reads, { message: "a phone asks for setup and is refused" }).toBeGreaterThan(refusedReads);
  await machinePage.getByText("First, your agents", { exact: true }).waitFor();
  await expect(machineCard, "a phone, refused setup, goes straight to the agents").toHaveCount(0);

  machine.setup = createSetup();
  let releaseSlowRead;
  machine.setup.readGate = new Promise((resolve) => {
    releaseSlowRead = resolve;
  });
  await machinePage.reload();
  await machinePage.getByText("First, your agents", { exact: true }).waitFor();
  await expect(machineCard, "while the setup is read, the agents card shows").toHaveCount(0);
  machine.setup.readGate = null;
  releaseSlowRead();
  await machineCard.getByText("This computer", { exact: true }).waitFor();

  machine.setup = null;
  await machinePage.reload();
  await machinePage.getByText("First, your agents", { exact: true }).waitFor();
  await expect(machineCard, "an engine that does not report setup goes straight to the agents").toHaveCount(0);
  await machinePage.close();

  // First open with no CEO and no chat: an honest Home, nothing invented.
  await page.goto(origin);
  await page.getByRole("heading", { name: "Welcome to the workshop", exact: true }).waitFor();
  await page.getByText("Agents are not reported yet", { exact: true }).waitFor();
  await expect(page.getByRole("textbox")).toHaveCount(0);
  await expect(crew.getByRole("button", { name: /^CEO/ })).toContainText("not set up");
  await crew.getByText("No goblins at work", { exact: true }).waitFor();
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  await expect(page.locator("[data-keycap]"), "no agent is ready, so going on is not yet the next step").toHaveCount(0);
  assert.equal(await page.locator("html").getAttribute("data-theme"), null, "night is the default theme");
  assert.equal(await page.locator(".ui").evaluate((node) => getComputedStyle(node).backgroundColor), NIGHT_CANVAS);
  assert.equal(requests.length, 0, "opening the shell reads and never writes");
  await review("first-open");

  // The controller reports a CEO: Home offers its one composer.
  const startupTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
  const ceoChat = { id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [startupTurn], takeovers: [] };
  fixture.turnEvents.set(startupTurn.id, [{ seq: 1, turn_id: startupTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: WORKSHOP_OPENED_AT }]);
  chats.push(ceoChat);
  fixture.ceoFixture = { project_id: "atlas", chat_id: ceoChat.id };
  const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
  await heroField.waitFor();
  await expect(heroField).toBeFocused();
  await expect(crew.getByRole("button", { name: /^CEO/ })).toContainText("all projects");
  await expect(page.getByRole("button", { name: "Attach", exact: true })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Dictate", exact: true })).toHaveAttribute("aria-pressed", "false");
  await expect(page.getByRole("button", { name: "Dictate", exact: true })).toBeEnabled();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  await page.mouse.move(0, 0);
  await review("home-empty");

  // Shift Tab switches Ask first and Away. The composer's outline, the mode word and the sidebar row follow.
  const composer = page.locator("[data-mode]");
  const awayRow = crew.getByRole("button", { name: "Away", exact: true });
  await expect(composer).toHaveAttribute("data-mode", "ask");
  await expect(page.getByRole("button", { name: "Mode: Ask first. Shift Tab switches", exact: true })).toBeVisible();
  await expect(awayRow).toHaveAttribute("aria-pressed", "false");
  const askOutline = await composer.evaluate((node) => getComputedStyle(node).backgroundImage);
  await heroField.focus();
  await page.keyboard.press("Shift+Tab");
  await expect(composer).toHaveAttribute("data-mode", "away");
  await expect(heroField).toBeFocused();
  await expect(page.getByRole("button", { name: "Mode: Away. Shift Tab switches", exact: true })).toBeVisible();
  await expect(awayRow).toHaveAttribute("aria-pressed", "true");
  const awayOutline = await composer.evaluate((node) => getComputedStyle(node).backgroundImage);
  assert.notEqual(awayOutline, askOutline, "the outline changes with the mode");
  assert.ok(awayOutline.includes(GOLD), "Away is outlined in gold");
  assert.equal(posts("/away/on").length, 1, "the mode is the engine's: Shift Tab turns Away on once");
  await page.reload();
  await expect(page.locator("[data-mode]")).toHaveAttribute("data-mode", "away");
  await awayRow.click();
  await expect(composer).toHaveAttribute("data-mode", "ask");
  assert.equal(posts("/away/off").length, 1, "the sidebar row turns Away off once");
  const awayReport = page.getByRole("dialog", { name: "While you were away", exact: true });
  await awayReport.getByRole("button", { name: "Close", exact: true }).click();
  await expect(awayReport).toHaveCount(0);
  assert.equal(requests.length, 2, "switching Away is the only write");

  await heroField.fill("/");
  await expect(page.getByRole("listbox", { name: "Skills and commands", exact: true })).toHaveCount(0);
  await heroField.fill("");

  await expect(page.getByRole("status").filter({ hasText: "Lantern" })).toHaveCount(0);
  fixture.updates = {
    app_version: "2.0.0",
    checked_at_ms: Date.now(),
    updates: [{ kind: "agent", id: "lantern", name: "Lantern", installed_version: "0.4.1", available_version: "0.5.0", summary: "Faster startup", state: "ready", is_restart_required: false }],
  };
  await page.reload();
  const updateNotice = page.getByRole("status").filter({ hasText: "Lantern 0.5.0" });
  await updateNotice.waitFor();
  await expect(updateNotice).toContainText("Faster startup");
  await page.mouse.move(0, 0);
  await review("update-notice");
  await updateNotice.getByRole("button", { name: "Update", exact: true }).dblclick();
  await expect(updateNotice).toHaveCount(0);
  assert.equal(posts("/updates/agent/lantern/apply").length, 1, "the notice applies the one update it names, once");
  const unreadable = "The controller returned a response this screen does not understand.";
  fixture.updates = { app_version: "2.0.0", checked_at_ms: Date.now(), updates: [{ kind: "agent", id: "lantern", state: "half applied" }] };
  await page.reload();
  await page.getByRole("alert").filter({ hasText: unreadable }).waitFor();
  fixture.updates = null;
  await page.reload();
  await heroField.waitFor();
  await expect(page.getByRole("alert").filter({ hasText: unreadable })).toHaveCount(0);

  await checkStreaming(page, fixture, "no-preference");
  const reducedFixture = fixtureFor("ready");
  reducedFixture.nextTurnState = "running";
  const reducedPage = await openPage(reducedFixture, { reducedMotion: "reduce" });
  await reducedPage.goto(origin);
  await checkStreaming(reducedPage, reducedFixture, "reduce");
  await reducedPage.close();

  const asking = fixtureFor("waiting-question");
  const askingPage = await openPage(asking);
  await askingPage.goto(origin);
  const askingHome = askingPage.locator("[data-feature='home']");
  const askingField = askingHome.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
  await askingField.waitFor();
  const sidebarEntry = askingPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Command Center, 1 waiting", exact: true });
  await expect(sidebarEntry, "a waiting card shows on the sidebar entry, green with its count").toHaveAttribute("data-keycap", "");
  await expect(askingHome.getByRole("button", { name: /^Command Center/ }), "nothing sits under Home's composer").toHaveCount(0);
  await askingField.focus();
  for (let presses = 0; presses < 40 && !(await sidebarEntry.evaluate((node) => node === document.activeElement)); presses++) await askingPage.keyboard.press("Tab");
  await expect(sidebarEntry, "the keyboard reaches the waiting card from Home").toBeFocused();
  await askingPage.keyboard.press("Enter");
  await askingPage.getByRole("region", { name: "Command Center", exact: true }).getByText("Which task should run first?", { exact: true }).waitFor();
  await askingPage.setViewportSize(PHONE);
  await askingPage.goto(origin);
  await askingHome.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await expect(askingHome.getByRole("button", { name: /^Command Center/ }), "nothing sits under Home's composer on a phone").toHaveCount(0);
  await askingPage.getByRole("banner").getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click();
  await askingPage.getByText("Which task should run first?", { exact: true }).waitFor();
  await askingPage.close();

  const reading = fixtureFor("crew");
  const readingPage = await openPage(reading);
  await readingPage.goto(origin);
  await readingPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Login tests/ }).click();
  const readingCeo = readingPage.getByRole("region", { name: "CEO", exact: true });
  const readingPip = readingPage.getByRole("region", { name: "Login tests", exact: true });
  const PIP_WORDS = "The refresh timer starts after the token has expired.";
  await readingPip.getByText(PIP_WORDS, { exact: true }).waitFor();
  const textSize = (pane, words) => pane.getByText(words, { exact: true }).evaluate((node) => getComputedStyle(node).fontSize);
  const conversationSizes = async () => [await textSize(readingCeo, "The workshop is open."), await textSize(readingPip, PIP_WORDS)];
  assert.deepEqual(await conversationSizes(), ["16px", "14px"]);
  await readingCeo.getByRole("textbox", { name: "Tell the CEO", exact: true }).press("Control+Equal");
  assert.deepEqual(await conversationSizes(), ["20px", "16px"], "Ctrl Plus in a conversation makes every conversation's text a step larger");
  await readingPage.reload();
  await readingPip.getByText(PIP_WORDS, { exact: true }).waitFor();
  assert.deepEqual(await conversationSizes(), ["20px", "16px"], "the step is kept in this browser");
  const readingPipField = readingPip.getByRole("textbox", { name: "Message Pip", exact: true });
  await readingPipField.press("Control+Minus");
  await readingPipField.press("Control+Minus");
  assert.deepEqual(await conversationSizes(), ["14px", "12px"], "Ctrl Minus in a goblin's tile makes the text smaller");
  await readingPipField.press("Control+Minus");
  assert.deepEqual(await conversationSizes(), ["14px", "12px"], "the text stops at its smallest step");
  await readingPipField.press("Control+Digit0");
  assert.deepEqual(await conversationSizes(), ["16px", "14px"], "Ctrl Zero puts the text back");
  await readingPip.getByRole("button", { name: "New tile", exact: true }).click();
  await readingPage.getByRole("region", { name: "New tile", exact: true }).getByRole("textbox", { name: "Search", exact: true }).press("Control+Equal");
  assert.deepEqual(await conversationSizes(), ["16px", "14px"], "outside a conversation the keys are left to the browser");
  await readingPage.close();

  // A goblin at work appears in the crew. Clicking it opens its session as a tile right of the CEO.
  const pipTurn = { id: "pip-turn", session_id: "pip-session", state: "running", text: "Fix the failing login tests.", created_at_ms: 1, updated_at_ms: 1 };
  const pipChat = { id: "pip-chat", name: "Pip", title: "Implement login fix", kind: "codex", cwd: "/projects/atlas", model: null, created_at_ms: 3, updated_at_ms: 4, turns: [pipTurn], takeovers: [] };
  chats.push(pipChat);
  tasks.push({
    id: "login-quest",
    project_id: "atlas",
    title: "Login tests",
    state: "implementing",
    worktree: null,
    worktree_project_id: "atlas-worktree",
    steps: [{ id: "implement", kind: "implement", state: "running", chat_id: pipChat.id }],
    repairs_used: 0,
    repairs_by_signature: {},
    freshness_restarts: 0,
    cleanup: "retained",
    created_at_ms: 3,
    updated_at_ms: 4,
  });
  const metrics = JSON.stringify({ version: 1, kind: "metrics", title: "Suite", items: [{ label: "tests passed", value: "14" }, { label: "failed", value: "0" }] });
  fixture.turnEvents.set(pipTurn.id, [
    row(pipTurn, 1, "agent_plan", null, { entries: [{ content: "Find the cause", status: "completed" }, { content: "Fix the refresh", status: "in_progress" }, { content: "Run the suite", status: "pending" }], truncated: false }),
    row(pipTurn, 2, "message", "The refresh timer starts after the token has expired."),
    row(pipTurn, 3, "tool_start", null, { id: "a", name: "Read src/auth/session.rs" }, 1000),
    row(pipTurn, 4, "tool_end", null, { id: "a" }, 1400),
    row(pipTurn, 5, "tool_start", null, { id: "b", name: "Run cargo test login" }, 2000),
    row(pipTurn, 6, "tool_end", null, { id: "b", is_error: true }, 5400),
    row(pipTurn, 7, "message", `One test still assumed the old order.\n\n\`\`\`goblin-ui\n${metrics}\n\`\`\``),
    row(pipTurn, 8, "available_commands", null, { commands: [{ name: "test", description: "Run the suite" }] }),
  ]);
  const pipRow = crew.getByRole("button", { name: /^Login tests/ });
  await pipRow.waitFor();
  await expect(pipRow).toContainText("Pip");
  await expect(pipRow).toContainText("Atlas");
  await expect(pipRow).toHaveAccessibleName("Login tests, Pip, Builder, Atlas, working");
  await expect(pipRow.getByRole("img", { name: "working" })).toBeVisible();
  const beforeTile = requests.length;
  await pipRow.click();
  const pipTile = page.getByRole("region", { name: "Login tests", exact: true });
  await pipTile.waitFor();
  await expect(pipRow).toHaveAttribute("aria-current", "true");
  await expect(pipTile.locator("header .tile-detail")).toContainText("Pip");
  await pipTile.getByText("The refresh timer starts after the token has expired.", { exact: true }).waitFor();
  await pipTile.getByText("src/auth/session.rs", { exact: true }).waitFor();
  await pipTile.getByText("cargo test login", { exact: true }).waitFor();
  await pipTile.getByText("failed", { exact: true }).first().waitFor();
  await pipTile.getByRole("img", { name: "1 of 3 done" }).waitFor();
  await pipTile.getByRole("group", { name: "Suite" }).getByText("14", { exact: true }).waitFor();
  await pipTile.getByRole("status").filter({ hasText: "Working" }).waitFor();
  const pipReconnects = () => fixture.observations.filter((observation) => observation.turn === pipTurn.id).map((observation) => observation.after);
  await expect.poll(pipReconnects, { message: "every dropped stream reconnects after the last row it delivered" }).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8]);
  await expect(pipTile.getByText("The refresh timer starts after the token has expired.", { exact: true }), "a reconnect repeats no row").toHaveCount(1);
  await expect(pipTile.getByText("cargo test login", { exact: true })).toHaveCount(1);
  await expect.poll(() => placement(pipTile, ceo), { message: "the tile opens to the right of the CEO" }).toBe("right");
  await pipRow.click();
  await expect(page.getByRole("region", { name: "Login tests", exact: true })).toHaveCount(1);
  assert.equal(requests.length, beforeTile, "opening a session is a view, not a request");
  await page.mouse.move(0, 0);
  await review("tile-open");

  const pipField = pipTile.getByRole("textbox", { name: "Message Pip", exact: true });
  await pipField.fill("/");
  await expect(pipTile.getByRole("listbox", { name: "Skills and commands", exact: true }).getByRole("option")).toHaveText([/^\/test\s*Run the suite$/]);
  await pipField.fill("");

  // A message to a busy goblin queues, and the queue stays visible in its stream.
  await pipField.fill("Also cover the expired case.");
  await page.keyboard.press("Enter");
  await pipTile.getByRole("button", { name: /^Queued/ }).waitFor();
  assert.deepEqual(posts("/chats/pip-chat/queue").map((request) => request.body.text), ["Also cover the expired case."]);

  // Tiles split right or down from the launcher, maximize, resize and close. Closing never stops a session.
  await pipTile.getByRole("button", { name: "New tile", exact: true }).click();
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  await expect(launcher.getByRole("textbox", { name: "Search", exact: true })).toBeFocused();
  await expect(launcher.getByRole("button", { name: "Browser", exact: true })).toBeEnabled();
  await expect(launcher.getByRole("button", { name: "Terminal", exact: true })).toBeEnabled();
  await launcher.getByRole("button", { name: /^Login tests/ }).waitFor();
  await expect.poll(() => placement(launcher, pipTile), { message: "a new tile opens to the right" }).toBe("right");
  await launcher.getByRole("button", { name: "Place below", exact: true }).click();
  await expect.poll(() => placement(launcher, pipTile), { message: "the launcher moves below its tile" }).toBe("below");
  await launcher.getByRole("button", { name: "Place right", exact: true }).click();
  await expect.poll(() => placement(launcher, pipTile), { message: "the launcher moves back to the right" }).toBe("right");
  await launcher.getByRole("button", { name: "Place below", exact: true }).click();
  await expect.poll(() => placement(launcher, pipTile)).toBe("below");
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("sett");
  await launcher.getByRole("button", { name: /^Settings/ }).waitFor();
  await expect(launcher.getByRole("button", { name: /^Login tests/ })).toHaveCount(0);
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("");
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();
  await pipTile.getByRole("button", { name: "Maximize", exact: true }).click();
  await expect(commandCenter).toBeHidden();
  await expect(ceo, "a maximized tile takes the CEO's column too").toBeHidden();
  await pipTile.getByRole("button", { name: "Restore", exact: true }).click();
  await expect(commandCenter).toBeVisible();
  await expect(ceo).toBeVisible();
  const divider = page.getByRole("separator").first();
  const dividerBox = await divider.boundingBox();
  const widthBefore = (await ceo.boundingBox()).width;
  await page.mouse.move(dividerBox.x + dividerBox.width / 2, dividerBox.y + dividerBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(dividerBox.x + 90, dividerBox.y + dividerBox.height / 2, { steps: 8 });
  await page.mouse.up();
  await expect.poll(async () => (await ceo.boundingBox()).width, { message: "dragging the divider resizes the CEO and the tiles" }).toBeGreaterThan(widthBefore + 40);
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(commandCenter).toHaveCount(0);
  await page.reload();
  await pipTile.getByText("The refresh timer starts after the token has expired.", { exact: true }).waitFor();
  assert.equal(posts("/cancel").length + posts("/kill").length, 0, "closing a tile and reloading stop nothing");

  // A card waits: the Command Center turns green with its count, the chat points to it, and an answer goes through the question API.
  question.answer = null;
  fixture.permissions = [
    {
      id: "22222222-2222-4222-8222-222222222222",
      chat_id: pipChat.id,
      turn_id: pipTurn.id,
      title: "cargo test login -- --nocapture",
      tool_kind: "execute",
      options: [{ index: 0, kind: "allow_once", label: "Run tests" }, { index: 1, kind: "reject_once", label: "Deny" }],
      created_at_ms: Date.now(),
      expires_at_ms: Date.now() + 300000,
    },
  ];
  const greenButton = crew.getByRole("button", { name: "Command Center, 2 waiting", exact: true });
  await greenButton.waitFor();
  await expect(greenButton).toHaveAttribute("data-keycap", "");
  await expect(ceo.getByRole("button", { name: /^Command Center/ })).toHaveCount(0);
  await expect(ceo.getByText("2 cards wait in the Command Center", { exact: true })).toHaveCount(1);
  await expect(ceo.getByText("Waits in the Command Center", { exact: true })).toHaveCount(0);
  await expect(ceo.getByText(/^Run cargo test login -- --nocapture/)).toHaveCount(0);
  await expect(pipRow.getByRole("img", { name: "waiting" })).toBeVisible();
  await greenButton.click();

  // A permission request expires, so it is the first card. It is a run card and it names the goblin that asks.
  await commandCenter.getByText("cargo test login -- --nocapture", { exact: true }).waitFor();
  await commandCenter.getByText("1 of 2", { exact: true }).waitFor();
  await expect(commandCenter.getByText("Login tests", { exact: true })).toBeVisible();
  await expect(commandCenter.getByRole("button", { name: "Previous card", exact: true })).toBeDisabled();
  await commandCenter.getByRole("button", { name: "Next card", exact: true }).click();

  // The question card: who it is for, the question, its evidence, radio answers with the recommended one marked.
  await commandCenter.getByText("Which task should run first?", { exact: true }).waitFor();
  await commandCenter.getByText("2 of 2", { exact: true }).waitFor();
  await commandCenter.getByRole("img", { name: "Decision evidence, minutes" }).waitFor();
  const recommended = commandCenter.getByRole("radio", { name: /^Run checks/ });
  await expect(recommended).toHaveAttribute("aria-checked", "true");
  await expect(recommended).toContainText("recommended");
  // Beside another tile the title stays one line: the detail gives way before the name wraps.
  const titleLines = await pipTile.getByRole("heading", { name: "Login tests", exact: true }).evaluate((node) => node.getBoundingClientRect().height / parseFloat(getComputedStyle(node).lineHeight));
  assert.ok(titleLines < 1.5, "a narrow tile keeps its name on one line");
  await page.mouse.move(0, 0);
  await review("command-center");
  const other = commandCenter.getByRole("radio", { name: "Other", exact: true });
  await recommended.focus();
  await page.keyboard.press("3");
  await expect(other).toHaveAttribute("aria-checked", "true");
  const written = commandCenter.getByLabel("Your answer", { exact: true });
  await written.press("2");
  await expect(written).toHaveValue("2");
  await pipTile.getByRole("textbox", { name: "Message Pip", exact: true }).press("1");
  await expect(other).toHaveAttribute("aria-checked", "true");
  await pipTile.getByRole("textbox", { name: "Message Pip", exact: true }).fill("");
  for (const editor of ["contenteditable", "monaco-editor", "cm-editor", "xterm"]) {
    await commandCenter.evaluate((center, kind) => {
      const target = document.createElement("div");
      if (kind === "contenteditable") target.contentEditable = "true";
      else target.className = kind;
      target.tabIndex = 0;
      target.dataset.testEditor = kind;
      center.append(target);
      target.focus();
    }, editor);
    await page.keyboard.press("2");
    await expect(other).toHaveAttribute("aria-checked", "true");
    await commandCenter.locator("[data-test-editor]").evaluate((target) => target.remove());
  }
  await other.focus();
  await page.keyboard.press("Control+2");
  await expect(other).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("2");
  await expect(commandCenter.getByRole("radio", { name: "Review changes", exact: true })).toHaveAttribute("aria-checked", "true");
  await commandCenter.getByRole("button", { name: "Send decision", exact: true }).click();
  await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).waitFor();
  assert.deepEqual(question.answer, { kind: "choice", index: 1 });
  await expect(ceo.getByText(/^Run cargo test login -- --nocapture/)).toHaveCount(1);
  await expect(ceo.getByText("Waits in the Command Center", { exact: true })).toHaveCount(1);
  await expect(ceo.getByText(/cards wait in the Command Center$/)).toHaveCount(0);
  await expect(ceo.getByRole("button", { name: /^Command Center/ })).toHaveCount(0);

  // The last card needs no pager. Run allows the request once, through the permission API.
  await commandCenter.getByText("cargo test login -- --nocapture", { exact: true }).waitFor();
  await expect(commandCenter.getByRole("button", { name: "Next card", exact: true })).toHaveCount(0);
  await page.keyboard.press("2");
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();
  assert.deepEqual(fixture.permissionChoice, { option_index: 0 });
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  await expect(page.locator("aside [data-keycap]")).toHaveCount(0);

  const propose = (id, title, createdAtMs) => {
    const task = (project_id, taskTitle, instruction) => ({ project_id, title: taskTitle, instruction, base: "HEAD", worker: { selection: { mode: "auto" } }, reviewer: { selection: { mode: "auto" } }, gate: { argv: ["cargo", "test"] }, repair_budget: { total: 3, per_signature: 3 } });
    fixture.proposalSpecs.set(id, {
      id: `plan-${id}`,
      title,
      max_active: 1,
      nodes: [
        { id: "charge", task: task("atlas", "Retry failed charges", "Retry a failed charge twice, then hand the order to support.") },
        { id: "banner", depends_on: ["charge"], task: task("studio", "Show the retry banner", "Tell the customer the charge is being retried.") },
      ],
    });
    fixture.proposals.push({ id, chat_id: ceoChat.id, created_at_ms: createdAtMs, plan_id: `plan-${id}`, title, node_count: 2, project_ids: ["atlas", "studio"], state: "pending" });
  };
  propose("retry", "Checkout retry", Date.now() - 2000);
  propose("receipt", "Receipt banner", Date.now() - 1000);
  await crew.getByRole("button", { name: "Command Center, 2 waiting", exact: true }).waitFor();
  await commandCenter.getByRole("heading", { name: "Checkout retry", exact: true }).waitFor();
  await commandCenter.getByText("The CEO proposes this plan", { exact: true }).waitFor();
  await commandCenter.getByText("1 of 2", { exact: true }).waitFor();
  await expect(commandCenter.getByText("Atlas", { exact: true })).toBeVisible();
  await expect(commandCenter.getByText("Studio", { exact: true })).toBeVisible();
  await expect(commandCenter.getByRole("button", { name: "Approve", exact: true })).toBeEnabled();
  await expect(commandCenter.getByRole("button", { name: "Decline", exact: true })).toBeEnabled();
  await expect(commandCenter.getByText("Notes are not reported yet", { exact: true })).toBeVisible();
  await expect(commandCenter.getByRole("button", { name: /^Send/ })).toHaveCount(0);
  await page.mouse.move(0, 0);
  await review("plan-card");
  await commandCenter.getByRole("button", { name: "Approve", exact: true }).click();
  await commandCenter.getByRole("heading", { name: "Receipt banner", exact: true }).waitFor();
  await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).waitFor();
  await expect(commandCenter.getByRole("heading", { name: "Checkout retry", exact: true })).toHaveCount(0);
  assert.deepEqual(posts("/portfolio/proposals/retry/approve").map((request) => request.body), [{}]);
  assert.equal(posts("/portfolio/plans").length, 0, "an approval is recorded on the proposal, never as a separately submitted plan");
  assert.equal(fixture.proposals.find((proposal) => proposal.id === "retry").state, "approved");
  assert.deepEqual(fixture.plans.map((plan) => plan.id), ["plan-retry"]);
  await page.mouse.move(0, 0);
  await review("plan-advanced");
  await expect(commandCenter.getByRole("button", { name: "Next card", exact: true })).toHaveCount(0);
  await commandCenter.getByRole("button", { name: "Decline", exact: true }).click();
  const declineNote = commandCenter.getByRole("textbox", { name: "Decline note", exact: true });
  await declineNote.waitFor();
  await expect(commandCenter.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await commandCenter.getByRole("button", { name: "Back", exact: true }).click();
  await expect(commandCenter.getByRole("button", { name: "Approve", exact: true })).toBeVisible();
  assert.equal(posts("/decline").length, 0, "Back declines nothing");
  await commandCenter.getByRole("button", { name: "Decline", exact: true }).click();
  await declineNote.fill("Put the banner above the totals.");
  await commandCenter.getByRole("button", { name: "Decline", exact: true }).click();
  await commandCenter.getByRole("status").filter({ hasText: "Declined" }).waitFor();
  await commandCenter.getByText("Put the banner above the totals.", { exact: true }).waitFor();
  assert.deepEqual(posts("/portfolio/proposals/receipt/decline").map((request) => request.body), [{ note: "Put the banner above the totals." }]);
  assert.equal(fixture.proposals.find((proposal) => proposal.id === "receipt").note, "Put the banner above the totals.");
  assert.deepEqual(fixture.plans.map((plan) => plan.id), ["plan-retry"], "a decline admits nothing");
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  await expect(page.locator("aside [data-keycap]")).toHaveCount(0);

  // Esc in a goblin's field stops its turn through the cancel API.
  await pipTile.getByRole("textbox", { name: "Message Pip", exact: true }).focus();
  await page.keyboard.press("Escape");
  await pipTile.getByText("Stopped", { exact: true }).waitFor();
  assert.equal(posts("/chats/pip-chat/turns/pip-turn/cancel").length, 1);

  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(pipTile.getByRole("button", { name: /^Context/ })).toHaveCount(0);
  pipChat.usage = { turn_id: pipTurn.id, used: 84_000, size: 200_000, cost: { amount: 0.42, currency: "USD" }, reported_at_ms: Date.now() };
  const gauge = pipTile.getByRole("button", { name: "Context 42% full", exact: true });
  await gauge.waitFor();
  await gauge.click();
  const usage = page.getByRole("region", { name: "Usage", exact: true });
  await usage.getByText("Usage is not reported yet", { exact: true }).waitFor();
  const contextRow = usage.getByRole("button", { name: /^Login tests/ });
  await expect(contextRow).toHaveAttribute("aria-expanded", "true");
  await expect(contextRow).toContainText("Pip, 84K of 200K, $0.42");
  await usage.getByText("42%", { exact: true }).first().waitFor();
  await expect(usage.getByRole("button", { name: /^Goblin CEO/ })).toHaveCount(0);
  await expect(usage.getByRole("button", { name: "Compact now", exact: true })).toHaveCount(0);
  assert.equal(posts("/compact").length, 0);
  await pipTile.getByRole("button", { name: "Close tile", exact: true }).click();

  await usage.getByRole("button", { name: "New tile", exact: true }).click();
  await expect(launcher.getByRole("button", { name: "Usage", exact: true })).toBeEnabled();
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("help");
  await launcher.getByRole("button", { name: /^Help/ }).click();
  const help = page.getByRole("region", { name: "Help", exact: true });
  await help.getByRole("textbox", { name: "Ask the CEO", exact: true }).fill("How do I stop a goblin?");
  await page.keyboard.press("Enter");
  await ceo.getByText("How do I stop a goblin?").waitFor();
  assert.equal(posts("/chats/ceo-chat/queue").at(-1).body.text, "How do I stop a goblin?");
  const helpTurn = ceoChat.turns.at(-1);
  fixture.turnEvents.set(helpTurn.id, [row(helpTurn, 1, "message", "Press Esc in its field.")]);
  helpTurn.state = "completed";
  await ceo.getByText("Press Esc in its field.", { exact: true }).waitFor();
  await help.getByRole("button", { name: /^Go away/ }).click();
  await expect(awayRow).toHaveAttribute("aria-pressed", "true");
  await awayRow.click();
  await expect(awayRow).toHaveAttribute("aria-pressed", "false");
  await awayReport.getByRole("button", { name: "Close", exact: true }).click();
  await help.getByRole("button", { name: "Close tile", exact: true }).click();

  fixture.playbooks = [
    { id: "bug-fix", title: "Bug fix", when_to_use: "A defect with a failing test", default_tier: "standard", rules: ["Write the failing test first"], stages: [{ id: "fix", title: "Fix", role: "implement", connectors: [] }] },
  ];
  await crew.getByRole("button", { name: "Settings", exact: true }).click();
  const settingsList = page.getByRole("region", { name: "Settings", exact: true });
  const reported = [
    ["Agents", ["Accounts are not reported yet", "Agents are not reported yet"]],
    ["Keys", ["Keys are not reported yet"]],
    ["Storage", ["Storage is not reported yet"]],
    ["CEO", ["claude code"]],
    ["Playbooks", ["Bug fix"]],
    ["Connectors", ["Browser tools"]],
    ["About", ["Updates are not reported yet"]],
  ];
  for (const [name, lines] of reported) {
    await openSettingsSection(settingsList, name);
    for (const line of lines) await settingsList.getByRole("group", { name, exact: true }).getByText(line, { exact: true }).waitFor();
    assert.equal(await settingsList.getByText(/[$%]|\d GB/).count(), 0, `${name} shows no figure the engine did not report`);
  }
  await expect(settingsList.getByRole("button", { name: /^Help/ })).toBeVisible();
  await page.mouse.move(0, 0);
  await review("settings-usage");

  // Both themes: Settings switches the theme and it holds across a reload.
  await crew.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("region", { name: "Settings", exact: true });
  await openSettingsSection(settings, "General");
  await settings.getByRole("radio", { name: "Light", exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  assert.equal(await page.locator(".ui").evaluate((node) => getComputedStyle(node).backgroundColor), LIGHT_CANVAS);
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect(settings.getByRole("radio", { name: "Light", exact: true })).toHaveAttribute("aria-checked", "true");
  await settings.getByRole("button", { name: "Reset Theme", exact: true }).click();
  assert.equal(await page.locator("html").getAttribute("data-theme"), null, "Reset puts the theme back to night");
  await expect(settings.getByRole("button", { name: "Reset Theme", exact: true })).toHaveCount(0);
  await openSettingsSection(settings, "About");
  await expect(settings.getByRole("button", { name: /^Classic workspace/ })).toBeVisible();
  await settings.getByRole("button", { name: "Close tile", exact: true }).click();

  // Phone width 390: one top bar, one pane, no sidebar and no bottom navigation.
  question.answer = null;
  await page.setViewportSize(PHONE);
  await expect(crew).toHaveCount(0);
  await expect(page.getByRole("navigation")).toHaveCount(0);
  await expect(page.getByRole("banner")).toHaveCount(1);
  await expect(ceo).toBeVisible();
  await expect(page.getByRole("button", { name: "CEO, conversation" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  const smallTargets = await page.evaluate(() =>
    [...document.querySelectorAll(".ui button")]
      .map((button) => button.getBoundingClientRect())
      .filter((box) => box.width > 0 && (box.width < 44 || box.height < 44))
      .map((box) => `${Math.round(box.width)}x${Math.round(box.height)}`),
  );
  assert.deepEqual(smallTargets, [], "touch targets are 44px");
  await page.getByRole("button", { name: "Login tests, Pip, Builder, Atlas", exact: true }).click();
  await page.getByText("The refresh timer starts after the token has expired.", { exact: true }).waitFor();
  await expect(page.getByRole("banner")).toContainText("Login tests");
  await expect(page.getByRole("banner")).toContainText("Pip");
  await expect(page.getByRole("textbox", { name: "Message Pip", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click();
  await page.getByText("Which task should run first?", { exact: true }).waitFor();
  await expect(page.getByRole("banner")).toContainText("Command Center");
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(ceo).toBeVisible();
  await page.getByText("Pip found the cause: the session token refreshes after it has already expired.", { exact: true }).waitFor();
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));

  const wallWork = () => {
    const made = fixtureFor("crew");
    addCheckoutReview(made);
    made.turnEvents.set("ceo-startup-v1", []);
    return made;
  };
  for (const reducedMotion of ["no-preference", "reduce"]) {
    const completed = fixtureFor("crew");
    completed.tasks.find((task) => task.id === "login-quest").state = "ready";
    completed.chats.find((chat) => chat.id === "pip-chat").turns[0].state = "completed";
    addCheckoutReview(completed);
    const portraits = await openPage(completed, { reducedMotion });
    await portraits.goto(origin);
    const done = portraits.getByRole("button", { name: /^Login tests, .*done$/ }).locator("picture img");
    const source = () => done.evaluate(async (image) => {
      await image.decode();
      return image.currentSrc;
    });
    const still = /\/builder-[\w-]+\.png$/;
    if (reducedMotion === "reduce") {
      assert.match(await source(), still);
      const moving = await portraits.locator("picture img").evaluateAll(async (images) => {
        await Promise.all(images.map((image) => image.decode()));
        return images.filter((image) => !image.currentSrc.endsWith(".png")).map((image) => image.currentSrc);
      });
      assert.deepEqual(moving, [], "the CEO and working and done goblins all start still with reduced motion");
    } else {
      const playback = await done.evaluate(async (image) => {
        if (!image.complete) await new Promise((resolve) => image.addEventListener("load", resolve, { once: true }));
        const [animation] = image.getAnimations();
        const { duration, iterations } = animation.effect.getTiming();
        const src = image.currentSrc;
        await animation.finished;
        return { src, duration, iterations };
      });
      assert.match(playback.src, /\/done-[\w-]+\.webp$/);
      assert.equal(playback.duration, DONE_LOOP_MS);
      assert.equal(playback.iterations, 1);
      await expect(done).toHaveAttribute("src", still);
      assert.match(await source(), still);
      assert.equal(await done.evaluate((image) => image.getAnimations().length), 0);
    }
    await portraits.close();
  }

  for (const theme of ["night", "light"]) {
    const workshop = wallWork();
    const wallPage = await openPage(workshop);
    await wallPage.addInitScript((value) => localStorage.setItem("goblins-theme", value), theme);
    const fetchedArt = [];
    wallPage.on("response", (response) => {
      const name = /\/assets\/(workshop-[a-z]+(?:-light)?)-[\w-]+\.webp$/.exec(response.url())?.[1];
      if (name) fetchedArt.push(`${name} ${response.status()}`);
    });
    const wall = wallPage.locator('[data-feature="wall"]');
    const wallCrew = wallPage.getByRole("complementary", { name: "Crew" });
    const sceneName = (mode) => `workshop-${mode}${theme === "light" ? "-light" : ""}`;
    const expectScene = async (mode) => {
      await expect(wall).toHaveAttribute("data-scene", mode);
      const size = await wall.evaluate(async (node) => {
        const picture = new Image();
        picture.src = /url\("([^"]+)"\)/.exec(getComputedStyle(node).backgroundImage)[1];
        await picture.decode();
        await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        return `${picture.naturalWidth}x${picture.naturalHeight}`;
      });
      assert.equal(size, SCENE_SIZE, `${theme} ${mode} decodes whole`);
    };
    const expectReadable = async (label, scope = "main") => {
      await wallPage.mouse.move(0, 0);
      await settle(wallPage);
      assert.deepEqual(failing(await contrastOverWall(wallPage, scope)), [], `${theme} ${label}: text keeps 4.5 to 1 and marks 3 to 1 against the wall`);
    };
    await wallPage.goto(origin);
    await wallPage.getByRole("heading", { name: "What are we building?", exact: true }).waitFor();
    const emptyComposer = wallPage.getByRole("textbox", { name: /^Tell the CEO/ });
    await emptyComposer.fill("Draft on Home");
    await wallCrew.getByRole("button", { name: /^CEO/ }).click();
    await expect(emptyComposer).toBeFocused();
    await expect(emptyComposer).toHaveValue("Draft on Home");
    await expect(wallPage.getByRole("heading", { name: "What are we building?" })).toBeVisible();
    await emptyComposer.fill("");
    assert.equal(await wallPage.locator(".ui").evaluate((node) => getComputedStyle(node).backgroundColor), theme === "light" ? LIGHT_CANVAS : NIGHT_CANVAS);
    await expectScene("regular");
    await expectReadable("Home");
    await wallPage.setViewportSize(PHONE);
    await expect(wallCrew).toHaveCount(0);
    await expectScene("regular");
    await expectReadable("Home on a phone", ".ui");
    assert.deepEqual(fetchedArt, [`${sceneName("regular")} 200`], "Home fetches only its own scene once");

    await wallPage.setViewportSize(DESKTOP);
    await expect(wallPage.getByRole("button", { name: "CEO, conversation" })).toHaveCount(0);
    await emptyComposer.fill("Run the login checks");
    await emptyComposer.press("Enter");
    await expect(wallPage.getByText("Run the login checks", { exact: false }).first()).toBeVisible();
    await expect(wallPage.getByRole("heading", { name: "What are we building?" })).toHaveCount(0);
    assert.deepEqual(workshop.requests.filter((request) => request.path.endsWith("/chats/ceo-chat/queue")).map((request) => request.body.text), ["Run the login checks"]);
    addLongCeoConversation(workshop);
    await wallPage.reload();
    await wallPage.getByText(LONG_CONVERSATION_END, { exact: true }).waitFor();
    await expectScene("working");
    await expectReadable("the CEO's conversation down to the composer");
    await wallCrew.getByRole("button", { name: "Search", exact: true }).click();
    await wallPage.locator('[data-feature="launcher"]').getByRole("button", { name: "Goblin", exact: true }).click();
    const crewTile = wallPage.locator('[data-feature="crew"]');
    await expect(crewTile.locator("[data-square]")).toHaveCount(2);
    await expectReadable("the CEO and Crew tile");
    await crewTile.getByRole("button", { name: "Close tile", exact: true }).click();
    await wallCrew.getByRole("button", { name: /^Login tests/ }).click();
    await wallCrew.getByRole("button", { name: /^Checkout review/ }).click();
    await wallPage.getByRole("region", { name: "Checkout review", exact: true }).getByText(CHECKOUT_LINE, { exact: true }).waitFor();
    await wallPage.getByRole("textbox", { name: "Message Pip", exact: true }).focus();
    const goblins = wallPage.locator('[data-feature="goblin"]');
    await expect(goblins).toHaveCount(2);
    const gradient = async (tile) => {
      const background = await tile.evaluate((node) => getComputedStyle(node).backgroundImage);
      assert.match(background, /^linear-gradient/);
      assert.doesNotMatch(background, /url\(/);
    };
    await gradient(goblins.first());
    await gradient(goblins.last());
    assert.equal(await placement(goblins.first(), wall), "right");
    await expectReadable("the CEO's column and two goblin tiles");
    await wallPage.setViewportSize(PHONE);
    await expect(wallCrew).toHaveCount(0);
    await expect(wall).toHaveCount(0);
    await gradient(goblins.locator(".."));
    await expectReadable("a goblin's stream and plan on a phone", ".ui");
    const workScenes = ["regular", "working"].map((mode) => `${sceneName(mode)} 200`);
    assert.deepEqual(fetchedArt, workScenes, "open work fetches the working scene once and never the Away scene");

    await wallPage.setViewportSize(DESKTOP);
    await wallCrew.getByRole("button", { name: "Away", exact: true }).click();
    await expectScene("afk");
    await expectReadable("the CEO and goblins while Away");
    assert.deepEqual(fetchedArt, [...workScenes, `${sceneName("afk")} 200`], "Away fetches its scene once");
    await wallPage.close();

    const crewPage = await openPage(fixtureFor("shows"), { viewport: PHONE, reducedMotion: "reduce" });
    await crewPage.addInitScript((value) => localStorage.setItem("goblins-theme", value), theme);
    await crewPage.goto(origin);
    await crewPage.getByRole("button", { name: "New tile", exact: true }).click();
    await crewPage.locator('[data-feature="launcher"]').getByRole("button", { name: "Goblin", exact: true }).click();
    await expect(crewPage.locator("[data-square]")).toHaveCount(20);
    await settle(crewPage);
    assert.deepEqual(failing(await contrastOverWall(crewPage, '[data-feature="crew"]')), [], `${theme} Crew names and steps stay legible on a phone`);
    await crewPage.close();
  }

  const touchFixture = fixtureFor("crew");
  const touchPage = await openPage(touchFixture, { viewport: PHONE, hasTouch: true });
  const touchBar = touchPage.getByRole("banner");
  const touchHome = touchPage.getByText("The workshop is open.", { exact: true });
  const touchField = touchPage.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
  await touchPage.goto(origin);
  await touchHome.waitFor();
  await expect(touchPage.getByRole("complementary", { name: "Crew" })).toHaveCount(0);
  const smallTouchTargets = await touchPage.evaluate(() =>
    [...document.querySelectorAll(".ui button")]
      .map((button) => button.getBoundingClientRect())
      .filter((box) => box.width > 0 && (box.width < 44 || box.height < 44))
      .map((box) => `${Math.round(box.width)}x${Math.round(box.height)}`),
  );
  assert.deepEqual(smallTouchTargets, [], "every touch target on a phone's Home is 44px");

  await touchBar.getByRole("button", { name: "New tile", exact: true }).tap();
  const touchLauncher = touchPage.locator('[data-feature="launcher"]');
  await touchLauncher.getByRole("button", { name: "Goblin", exact: true }).tap();
  await expect(touchLauncher).toHaveCount(0);
  const touchSquare = touchPage.locator('[data-feature="crew"] [data-square="0"]');
  await expect(touchSquare).toHaveAccessibleName(/^Login tests, Pip/);
  await touchSquare.tap();
  await expect(touchBar).toContainText("Login tests");
  await expect(touchPage.getByRole("textbox", { name: "Message Pip", exact: true })).toBeVisible();
  await touchBar.getByRole("button", { name: "Back", exact: true }).tap();
  await touchHome.waitFor();

  await touchPage.locator('[data-feature="crew-faces"]').getByRole("button", { name: /^Login tests, Pip/ }).tap();
  await expect(touchBar).toContainText("Login tests");
  await expect(touchPage.getByRole("textbox", { name: "Message Pip", exact: true })).toBeVisible();
  await touchBar.getByRole("button", { name: "Back", exact: true }).tap();
  await touchHome.waitFor();

  await touchBar.getByRole("button", { name: /^Command Center/ }).tap();
  await expect(touchBar).toContainText("Command Center");
  await touchBar.getByRole("button", { name: "Back", exact: true }).tap();
  await touchHome.waitFor();

  await touchField.tap();
  await expect(touchField).toBeFocused();
  await touchField.fill(TOUCH_MESSAGE);
  await touchPage.getByRole("button", { name: "Send", exact: true }).tap();
  await expect
    .poll(() => touchFixture.requests.filter((request) => request.path.endsWith("/chats/ceo-chat/queue")).map((request) => request.body.text), { message: "one tap on Send sends the message once" })
    .toEqual([TOUCH_MESSAGE]);
  await touchPage.close();

  assert.deepEqual(errors, []);
  console.log(
    "Shell browser check passed against the fixture controller: first open, mode switch, a streaming CEO turn, a goblin tile, tile split, maximize, resize and close, Command Center question and permission cards, stop, both themes and phone width 390, text and marks readable over the rendered wall in night and light, and a touch screen that opens the launcher, the Crew tile, a goblin and the Command Center and sends from the composer by tapping.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
