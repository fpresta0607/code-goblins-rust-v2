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
const NIGHT_WAITING = "rgb(255, 194, 51)";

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
  call("pulls-listed", "github", "listPullRequests", "pending", 10),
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

const reviewAction = async (name, action) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["narrow", { width: 980, height: 800 }]]) {
      await page.setViewportSize(viewport);
      await action.focus();
      await settle();
      for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], rule);
      assert.deepEqual(await page.evaluate(outsideViewport), []);
      if (output) await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
    }
  }
};

const review = async (name) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await connectors.waitFor();
      await expect(page.getByRole("button", { name: "Import", exact: true })).toHaveCount(label === "phone" ? 0 : 1);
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
  await expect(row("GitHub")).toContainText("2 tools, 1 waiting");
  await expect(row("Sentry")).toContainText("1 tool");
  await expect(row("Browser tools").getByRole("img"), "a connector that is on and quiet needs no mark").toHaveCount(0);
  await expect(row("GitHub").getByRole("img", { name: "waiting", exact: true })).toBeVisible();
  await expect(row("Sentry")).toContainText("off");
  const logo = (name) => row(name).locator('span[aria-hidden="true"]').first().evaluate((mark) => mark.style.maskImage);
  const [githubMark, sentryMark] = [await logo("GitHub"), await logo("Sentry")];
  assert.match(githubMark, /^url\("data:image\/svg\+xml|\.svg"\)$/, "a connector wears the repository's own mark");
  assert.match(sentryMark, /^url\("data:image\/svg\+xml|\.svg"\)$/);
  assert.notEqual(githubMark, sentryMark, "each connector wears its own mark");
  await expect(row("Browser tools").locator(":scope > svg"), "a connector without a mark of its own shows the plug").toHaveCount(1);
  const importButton = tile.getByRole("button", { name: "Import", exact: true });
  await expect(importButton).toBeEnabled();
  await expect(tile.getByRole("button", { name: /add|sign in|install|connect/i })).toHaveCount(0);
  await expect(tile.getByRole("textbox")).toHaveCount(0);
  for (const name of ["Browser tools", "GitHub", "Sentry"]) await expect(row(name)).toHaveAttribute("aria-expanded", "false");
  await review("connections-list");

  const oauth = (id) => `/v2/mcp/servers/${id}/oauth`;
  const signOutRequest = (id) => ({ path: `${oauth(id)}/sign-out`, body: { project_id: "atlas" } });
  const projectAccess = detail.getByRole("group", { name: "Project access" });
  const browserAccounts = page.waitForResponse(origin + oauth("browser-tools"));
  await row("Browser tools").click();
  const status = await browserAccounts;
  assert.deepEqual(await status.json(), { accounts: [] });
  await expect(projectAccess).toHaveCount(0);
  fixture.oauthGrants.add("github:atlas");
  fixture.oauthGrants.add("sentry:atlas");
  const signOut = detail.getByRole("button", { name: "Sign out", exact: true });
  await row("GitHub").click();
  await expect(row("GitHub")).toHaveAttribute("aria-expanded", "true");
  await expect(projectAccess).toContainText("Signed in with OAuth");
  await expect(signOut).toBeEnabled();
  await expect(detail.getByRole("listitem")).toHaveText(["Profile needs sign-in", "Runs on a remote server", "Asks you before each call"]);
  const factColor = (text) => detail.getByRole("listitem").filter({ hasText: text }).evaluate((item) => getComputedStyle(item).color);
  assert.equal(await factColor("Profile needs sign-in"), NIGHT_WAITING, "the fact that needs the owner stands out");
  assert.notEqual(await factColor("Runs on a remote server"), NIGHT_WAITING);
  const tools = detail.getByRole("group", { name: "Tools", exact: true });
  await expect(tools.getByText("Search issues", { exact: true })).toBeVisible();
  await expect(tools.getByText("Create issue", { exact: true })).toBeVisible();
  await expect(detail.getByText(/^[a-z]+(?:_[a-z]+)+$/), "no tool is shown as its identifier").toHaveCount(0);
  const past = detail.getByRole("group", { name: "Tool calls", exact: true });
  for (const reducedMotion of ["no-preference", "reduce"]) {
    await page.emulateMedia({ reducedMotion });
    await expect(past.getByText(/^(Search issues|Create issue|List pull requests)$/)).toHaveText(["Search issues", "List pull requests", "Create issue", "Create issue", "Create issue"]);
    await expect(past.getByText(/^(Atlas|Studio),/)).toHaveText(["Atlas, just now", "Atlas, 10m ago", "Atlas, 30m ago", "Studio, 3h ago", "Atlas, 2d ago"]);
    const endings = await past.evaluate((group) =>
      [...group.children]
        .filter((child) => child.tagName !== "H3")
        .map((line) => {
          const last = line.lastElementChild;
          return last.getAttribute("role") === "img" ? `mark ${last.getAttribute("aria-label")}` : `word ${last.textContent}`;
        }),
    );
    assert.deepEqual(endings, ["mark waiting", "mark working", "mark done", "word denied", "word outcome unknown"], "every call ends in a named state mark, or a word where no mark exists");
    if (reducedMotion === "reduce") assert.equal(await past.evaluate((group) => group.getAnimations({ subtree: true }).length), 0);
  }
  await page.emulateMedia({ reducedMotion: "no-preference" });
  const leaked = await page.evaluate(() => document.body.innerHTML);
  assert.ok(!leaked.includes("not-for-the-screen") && !leaked.includes("/secret/github-token") && !leaked.includes("<script>"), "nothing about where a connector lives or what it answered reaches the screen");
  assert.equal(await page.evaluate(() => "owned" in window), false);
  await review("connections-open");
  assert.deepEqual(requests, [], "browsing connections never writes");
  await signOut.click();
  await expect(projectAccess).toHaveCount(0);
  assert.deepEqual(requests, [signOutRequest("github")]);

  await past.getByRole("button", { name: /^Search issues/ }).click();
  const commandCenter = page.getByRole("region", { name: "Command Center", exact: true });
  await commandCenter.getByText('search_issues {"query":"login"}', { exact: true }).waitFor();
  await commandCenter.getByRole("button", { name: "Close tile", exact: true }).click();

  await row("GitHub").click();
  await expect(row("GitHub")).toHaveAttribute("aria-expanded", "false");
  await expect(detail).toHaveCount(0);
  await row("Sentry").click();
  await signOut.click();
  await expect(projectAccess).toHaveCount(0);
  const signOuts = [signOutRequest("github"), signOutRequest("sentry")];
  assert.deepEqual(requests, signOuts);
  for (const text of ["Runs its tools without asking", "List issues", "No calls yet"]) await expect(detail.getByText(text, { exact: true })).toBeVisible();
  await expect(detail.getByText("Profile needs sign-in", { exact: true })).toHaveCount(0);

  operations.push(call("snapshot", "browser-tools", "browser_snapshot", "awaiting_approval", 0, "studio"));
  await expect(row("Browser tools").getByRole("img", { name: "waiting", exact: true }), "a call that starts waiting shows on its connector").toBeVisible();

  const reads = [origin + "/v2/catalog", origin + oauth("sentry")];
  fixture.isOffline = true;
  await Promise.all(reads.map((url) => page.waitForEvent("requestfailed", (request) => request.url() === url)));
  const failure = tile.getByRole("alert");
  await failure.waitFor();
  await expect(row("GitHub")).toBeVisible();
  fixture.isOffline = false;
  await Promise.all([
    ...reads.map((url) => page.waitForResponse(url)),
    failure.getByRole("button", { name: "Retry", exact: true }).click(),
  ]);
  await expect(failure).toHaveCount(0);

  assert.deepEqual(requests, signOuts, "browsing connections adds no writes");
  const endpoint = "https://weather.example/mcp";
  const manifest = JSON.stringify({
    $schema: "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json",
    name: "io.example/weather", description: "Weather", version: "1.2.3",
    remotes: [{ type: "streamable-http", url: endpoint }],
  });
  const server = {
    id: "io-example-weather", label: "io.example/weather 1.2.3", enabled: true, approval_required: true, is_registry_import: true,
    project_roots: ["/projects/atlas"], environment_id: null, auth_profile_id: null,
    transport: { kind: "http", url: endpoint }, allowed_tools: ["forecast", "read_alerts"],
  };
  const preview = { revision: 1, project_id: "atlas", connector: { server, version: "1.2.3", environment: null } };
  const imports = [];
  await page.route(`${origin}/v2/mcp/import`, async (route) => {
    const body = route.request().postDataJSON();
    imports.push(body);
    if (body.confirm) catalog.document.mcp_servers.push(server);
    await route.fulfill({ json: body.confirm ? { saved: true } : { review: preview } });
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await importButton.click();
  const reviewButton = tile.getByRole("button", { name: "Review", exact: true });
  await expect(reviewButton).toBeDisabled();
  await tile.getByRole("button", { name: "Project: Atlas", exact: true }).click();
  const file = tile.locator('input[type="file"]');
  await file.setInputFiles({ name: "server.json", mimeType: "application/json", buffer: Buffer.alloc(65537) });
  await reviewButton.click();
  await expect(tile.getByRole("alert")).toContainText("64 KiB");
  assert.deepEqual(imports, []);
  await file.setInputFiles({ name: "server.json", mimeType: "application/json", buffer: Buffer.from(manifest) });
  await tile.getByRole("textbox", { name: "Allowed tools" }).fill("forecast, read_alerts");
  await page.keyboard.press("Tab");
  await expect(reviewButton).toBeFocused();
  await page.keyboard.press("Enter");
  const confirm = tile.getByRole("button", { name: "Confirm import", exact: true });
  await expect(confirm).toBeVisible();
  const expected = { project_id: "atlas", manifest, allowed_tools: server.allowed_tools };
  assert.deepEqual(imports, [expected]);
  assert.ok(!catalog.document.mcp_servers.includes(server));
  for (const [name, value] of [["Endpoint", endpoint], ["Connector", server.label], ["Allowed tools", "forecast, read_alerts"]]) {
    await expect(tile.getByRole("group", { name, exact: true })).toContainText(value);
  }
  await reviewAction("import", confirm);
  await confirm.click();
  await expect(row("io.example/weather")).toContainText("2 tools");
  assert.deepEqual(imports, [expected, { ...expected, confirm: preview }]);
  assert.deepEqual(requests, signOuts, "import never requests an installation or tool call");

  const login = "https://login.example/authorize";
  const origins = { resource_origin: "https://weather.example", issuer_origin: "https://login.example" };
  await page.context().route(login, (route) => {
    fixture.oauthGrants.add(`${server.id}:atlas`);
    return route.fulfill({ body: "Signed in", contentType: "text/plain" });
  });
  await row("io.example/weather").click();
  const account = detail.getByRole("group", { name: "Project access" });
  await expect(account).toContainText("Atlas");
  await expect(account).not.toContainText("Studio");
  await expect(account).toContainText("Signed out");
  const signIn = account.getByRole("button", { name: "Sign in", exact: true });
  await signIn.focus();
  await page.keyboard.press("Enter");
  const open = account.getByRole("link");
  await expect(open).toHaveAttribute("href", "https://weather.example/authorize");
  const warning = account.getByText("weather.example will receive access granted at login.example", { exact: true });
  await expect(warning).toHaveCount(0);
  fixture.oauthIssuers.set(server.id, origins.issuer_origin);
  await signIn.click();
  await expect(warning).toBeVisible();
  await expect(open).toHaveCount(0);
  await account.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(warning).toHaveCount(0);
  await expect(open).toHaveCount(0);
  await signIn.click();
  await expect(warning).toBeVisible();
  const allow = account.getByRole("button", { name: "Confirm", exact: true });
  await reviewAction("oauth-confirm", allow);
  await page.keyboard.press("Enter");
  await expect(warning).toHaveCount(0);
  await expect(open).toHaveAccessibleName("Open login.example");
  await expect(open).toHaveAttribute("rel", "noopener noreferrer");
  await expect(open).toHaveAttribute("href", login);
  await reviewAction("oauth", open);
  await page.setViewportSize(DESKTOP);
  const popup = page.waitForEvent("popup");
  await open.click();
  const provider = await popup;
  await expect(provider.getByText("Signed in")).toBeVisible();
  await provider.close();
  await expect(account).toContainText("Signed in with OAuth");
  await expect(open).toHaveCount(0);
  await account.getByRole("button", { name: "Sign out" }).click();
  await expect(account).toContainText("Signed out");
  const start = { path: `${oauth(server.id)}/start`, body: { project_id: "atlas", approve_encrypted_store: false } };
  assert.deepEqual(requests, [
    ...signOuts,
    start, start, start,
    { ...start, body: { ...start.body, confirm: origins } },
    signOutRequest(server.id),
  ]);
  await page.setViewportSize(PHONE);
  await expect(crew).toHaveCount(0);
  await expect(importButton).toHaveCount(0);
  await expect(account).toHaveCount(0);
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await settle();
    if (output) await page.screenshot({ path: path.join(output, `oauth-${theme}-phone.png`) });
  }
  await page.goto(`${origin}/#legacy`);
  await page.getByRole("status").filter({ hasText: "Connected" }).waitFor();
  await page.getByRole("button", { name: "Toggle project navigation", exact: true }).click();
  await page.getByRole("complementary", { name: "Project navigation" }).getByRole("button", { name: "Connections", exact: true }).click();
  const classic = page.getByRole("region", { name: "Connections", exact: true });
  await classic.getByRole("button", { name: "MCP", exact: true }).click();
  await expect(classic.getByRole("button", { name: /Browser tools/ })).toBeVisible();
  await expect(classic.getByRole("button", { name: "Import", exact: true })).toHaveCount(0);
  assert.deepEqual(errors, []);
  console.log("Connections passed in both themes with calls, approvals, offline state and reviewed desktop import and sign-in.");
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
