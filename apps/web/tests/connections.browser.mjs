import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const MINUTE = 60_000;

const fixture = createFixtureController();
const { requests, chats, catalog, operations, approvals } = fixture;
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const ceoTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [ceoTurn], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(ceoTurn.id, [{ seq: 1, turn_id: ceoTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);

catalog.document.auth_profiles.push({ id: "github-login", label: "GitHub login", enabled: true, kind: "bearer_token", readiness: "needs_login", credential: { kind: "file", path: "/secret/github-token" }, project_roots: [] });
catalog.document.mcp_servers.push(
  { id: "github", label: "GitHub", enabled: true, transport: { kind: "http", url: "https://mcp.example/?key=not-for-the-screen" }, auth_profile_id: "github-login", allowed_tools: ["search_issues", "create_issue"], approval_required: true, project_roots: [] },
  { id: "sentry", label: "Sentry", enabled: false, transport: { kind: "http", url: "https://sentry.example" }, allowed_tools: ["list_issues"], approval_required: false, project_roots: [] },
);
const call = (operation_id, server_id, tool, state, minutesAgo, project_id = "atlas") => ({
  operation_id,
  project_id,
  server_id,
  tool,
  state,
  result: state === "complete" ? { content: [{ type: "text", text: "<script>window.owned = 1</script>" }] } : null,
  error: null,
  created_at_ms: Date.now() - minutesAgo * MINUTE,
});
operations.push(
  call("issue-made", "github", "create_issue", "complete", 30),
  call("search-login", "github", "search_issues", "awaiting_approval", 0),
  call("issue-refused", "github", "create_issue", "denied", 180, "studio"),
  call("issue-lost", "github", "create_issue", "uncertain", 60 * 24 * 2),
);
approvals.push({ operation_id: "search-login", project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: { query: "login" }, created_at_ms: Date.now() });

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error") return;
  if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
  errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="connections"]');
const connectors = tile.getByRole("group", { name: "Connectors", exact: true });
const row = (name) => connectors.getByRole("button", { name: new RegExp(`^${name} `) });
const detail = page.locator('[data-feature="connection-detail"]');
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

const review = async (name) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await connectors.waitFor();
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${label}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${name} ${theme} ${label}: every control is on screen`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Connections", exact: true }).click();

  await expect(row("Browser tools")).toContainText("3 tools");
  await expect(row("GitHub")).toContainText("2 tools");
  await expect(row("Sentry")).toContainText("1 tool");
  await expect(row("Browser tools").getByRole("img", { name: "on", exact: true })).toBeVisible();
  await expect(row("GitHub").getByRole("img", { name: "waiting", exact: true })).toBeVisible();
  await expect(row("Sentry")).toContainText("off");
  const logo = (name) => row(name).locator('span[aria-hidden="true"]').first().evaluate((mark) => mark.style.maskImage);
  const [githubMark, sentryMark] = [await logo("GitHub"), await logo("Sentry")];
  assert.match(githubMark, /^url\("data:image\/svg\+xml|\.svg"\)$/, "a connector wears the repository's own mark");
  assert.match(sentryMark, /^url\("data:image\/svg\+xml|\.svg"\)$/);
  assert.notEqual(githubMark, sentryMark, "each connector wears its own mark");
  await expect(row("Browser tools").locator(":scope > svg"), "a connector without a mark of its own shows the plug").toHaveCount(1);
  await tile.getByText("Registry and sign-in not reported yet", { exact: true }).waitFor();
  await expect(tile.getByRole("button", { name: /add|sign in|install|connect/i })).toHaveCount(0);
  await expect(tile.getByRole("textbox")).toHaveCount(0);
  for (const name of ["Browser tools", "GitHub", "Sentry"]) await expect(row(name)).toHaveAttribute("aria-expanded", "false");
  await review("connections-list");

  await row("GitHub").click();
  await expect(row("GitHub")).toHaveAttribute("aria-expanded", "true");
  for (const fact of ["Remote server", "Asks first", "Needs sign-in"]) await expect(detail.getByText(fact, { exact: true })).toBeVisible();
  const tools = detail.getByRole("group", { name: "Tools", exact: true });
  await expect(tools.getByText("search_issues", { exact: true })).toBeVisible();
  await expect(tools.getByText("create_issue", { exact: true })).toBeVisible();
  const past = detail.getByRole("group", { name: "Approvals", exact: true });
  await expect(past.getByText(/^(search_issues|create_issue)$/)).toHaveText(["search_issues", "create_issue", "create_issue", "create_issue"]);
  await expect(past.getByText(/^(Atlas|Studio),/)).toHaveText(["Atlas, just now", "Atlas, 30m ago", "Studio, 3h ago", "Atlas, 2d ago"]);
  for (const mark of ["waiting", "ran", "unknown"]) await expect(past.getByRole("img", { name: mark, exact: true })).toBeVisible();
  await expect(past.getByText("denied", { exact: true })).toBeVisible();
  const leaked = await page.evaluate(() => document.body.innerHTML);
  assert.ok(!leaked.includes("not-for-the-screen") && !leaked.includes("/secret/github-token") && !leaked.includes("<script>"), "nothing about where a connector lives or what it answered reaches the screen");
  assert.equal(await page.evaluate(() => "owned" in window), false);
  await review("connections-open");

  await past.getByRole("button", { name: /^search_issues/ }).click();
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  await commandCenter.getByText('search_issues {"query":"login"}', { exact: true }).waitFor();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();

  await row("GitHub").click();
  await expect(row("GitHub")).toHaveAttribute("aria-expanded", "false");
  await expect(detail).toHaveCount(0);
  await row("Sentry").click();
  for (const text of ["No approval", "No calls yet"]) await expect(detail.getByText(text, { exact: true })).toBeVisible();
  await expect(detail.getByText("Needs sign-in", { exact: true })).toHaveCount(0);

  operations.push(call("snapshot", "browser-tools", "browser_snapshot", "awaiting_approval", 0, "studio"));
  await expect(row("Browser tools").getByRole("img", { name: "waiting", exact: true }), "a call that starts waiting shows on its connector").toBeVisible();

  fixture.isOffline = true;
  const failure = tile.getByRole("alert");
  await failure.waitFor();
  await expect(row("GitHub")).toBeVisible();
  fixture.isOffline = false;
  await failure.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(failure).toHaveCount(0);

  assert.deepEqual(requests, [], "the Connections tile reads and never writes");
  assert.deepEqual(errors, []);
  console.log("Connections browser check passed against the fixture controller: launcher, each connector with its mark, tool count and state, a row opened to its facts, tools and past approvals, a waiting approval opening the Command Center, registry and sign-in not reported yet, live state, a failed read, nothing written, both themes at desktop and phone width.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "connections-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
