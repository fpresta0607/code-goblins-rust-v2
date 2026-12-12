import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addProjectFiles } from "./feature-driver.mjs";
import { ARCHIVED_MESSAGE, ARCHIVED_REPLY, BACKUP_STATE_DIR, createFixtureController, isUnservedRoute, origin, serveArchive, serveBackup, serveDecisionModel, servePhone, serveShows } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const NARROW = { width: 1100, height: 800 };
const PHONE = { width: 390, height: 844 };
const NOW = Date.now();

const installed = (id, name, version, state, billing) => ({ id, name, version, state, billing, reason: null, sign_in: null });
const available = (id, name, version, parts = {}) => ({ id, name, version, state: "not_installed", installable: true, unavailable_reason: null, reason: null, ...parts });
const AGENTS = {
  agents: [installed("codex-acp", "Codex", "0.147.0", "needs_sign_in"), installed("claude-acp", "Claude Agent", "2.1.228", "ready", "plan"), installed("pi-acp", "pi ACP", "1.4.0", "ready", "per_use"), installed("gemini", "Gemini CLI", "0.9.1", "ready", "plan")],
  available: [
    available("opencode", "OpenCode", "1.0.3"),
    available("goose", "Goose", "1.9.0", { installable: false, unavailable_reason: "no build for this platform" }),
    available("qwen-code", "Qwen Code", "0.4.0"),
    available("kimi", "Kimi CLI", "1.2.0", { state: "failed", reason: { message: "the download stopped" } }),
  ],
};
const account = (id, agent_id, provider, provider_name, identity, parts) => ({ id, agent_id, provider, provider_name, identity, state: "signed_in", billing: "plan", ...parts });
const ACCOUNTS = [
  account("anthropic-dana", "claude-acp", "anthropic", "Anthropic", "dana@atlas.example", { plan_name: "Max", usage: { kind: "allowance", window: "week", used_ratio: 0.62 } }),
  account("anthropic-team", "claude-acp", "anthropic", "Anthropic", "team@atlas.example", { plan_name: "Max" }),
  account("openai-dana", "codex-acp", "openai", "OpenAI", "dana@atlas.example", { plan_name: "Plus", state: "signed_out" }),
  account("router-main", "pi-acp", "openrouter", "OpenRouter", "goblins-main", { billing: "per_use" }),
];
const choice = (id, name) => ({ id, name });
const TEAM_MODELS = {
  models: [
    { id: "default", name: "Default (recommended)" },
    { id: "sonnet", name: "Claude Sonnet 5.5", context_tokens: 1_000_000, input_price: 3, output_price: 15 },
    { id: "opus", name: "Claude Opus 5.5", context_tokens: 1_000_000, input_price: 4, output_price: 20 },
  ],
  modes: [choice("default", "Default"), choice("plan", "Plan")],
  efforts: [choice("low", "Low"), choice("high", "High"), choice("max", "Max")],
  settable_efforts: ["low", "high"],
  selected: { model: "default" },
  price_list: { source: "models.dev", dated_ms: Date.UTC(2026, 11, 11, 12), currency: "USD" },
};
const KEYS = [{ provider: "openrouter", provider_name: "OpenRouter", is_set: true, used_for: ["routing"] }, { provider: "elevenlabs", provider_name: "ElevenLabs", is_set: false, used_for: ["voices"], failure: "Key not ready. The keychain did not finish saving the change." }];
const update = (kind, id, name, from, to) => ({ kind, id, name, installed_version: from, available_version: to, summary: "faster tile resize", state: "ready", is_restart_required: false });
const UPDATES = { app_version: "2.0.0", checked_at_ms: NOW, updates: [update("app", "goblins", "Goblins", "2.0.0", "2.0.1"), update("agent", "codex-acp", "Codex", "0.147.0", "0.148.0")] };
const GIGABYTE = 1_000_000_000;
const STORAGE = { kinds: [{ kind: "worktrees", bytes: 8 * GIGABYTE, is_regenerable: false }, { kind: "build_caches", bytes: 6 * GIGABYTE, is_regenerable: true }], regenerable_limit_bytes: 50 * GIGABYTE, measured_at_ms: NOW };

function workshop() {
  const fixture = createFixtureController();
  fixture.permissions = [];
  fixture.question.answer = { kind: "skip" };
  fixture.isScriptingTurns = true;
  const turn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
  fixture.chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [turn], takeovers: [] });
  fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
  fixture.turnEvents.set(turn.id, [{ seq: 1, turn_id: turn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);
  return fixture;
}

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });

async function openPage(fixture, answers = {}) {
  const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    const { url } = message.location();
    if (!isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
  });
  await fixture.install(page);
  for (const [pathname, answer] of Object.entries(answers)) {
    await page.route(
      (url) => url.pathname === pathname,
      async (route) => {
        const { status = 200, body } = answer(route.request());
        if (status >= 400) fixture.failedOnPurpose.add(route.request().url());
        await route.fulfill({ status, json: body });
      },
    );
  }
  await page.goto(origin);
  return page;
}

const setTheme = (page, theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = (page) =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all([...document.images].map((image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui input, .ui h1, .ui h2, .ui h3")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

async function picture(page, name) {
  await page.mouse.move(0, 0);
  await settle(page);
  for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${name}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name}: no sideways scroll`);
  assert.deepEqual(await page.evaluate(outsideViewport), [], `${name}: every control is on screen`);
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.screenshot({ path: path.join(output, `${name}.png`) });
}

async function bothThemes(page, name) {
  for (const theme of ["night", "light"]) {
    await setTheme(page, theme);
    await picture(page, `${name}-${theme}`);
  }
  await setTheme(page, "night");
}

const crewOf = (page) => page.getByRole("complementary", { name: "Crew" });
const settingsOf = (page) => page.locator('[data-feature="settings"]');
const openFromSidebar = (page) => crewOf(page).getByRole("button", { name: "Settings", exact: true }).click();
const closeTile = (tile) => tile.getByRole("button", { name: "Close tile", exact: true }).click();
const navRow = (settings, name) => settings.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: new RegExp(`^${name}(, update waiting)?$`) });
const section = (settings, name) => settings.getByRole("group", { name, exact: true }).and(settings.locator("[data-feature^='settings-']"));
const focusedName = (page) => page.evaluate(() => document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.textContent ?? "");
const focusedSetting = (page) => page.evaluate(() => document.activeElement?.closest("[data-setting]")?.getAttribute("data-setting") ?? null);

try {
  const fixture = workshop();
  fixture.agents = structuredClone(AGENTS);
  fixture.updates = structuredClone(UPDATES);
  serveShows(fixture);
  serveDecisionModel(fixture);
  let isKeysBroken = true;
  let listedKeys = KEYS;
  let teamDefaults = {};
  const archived = serveArchive();
  const backedUp = serveBackup();
  const page = await openPage(fixture, {
    ...archived.answers,
    ...backedUp.answers,
    "/v2/accounts": () => ({ body: { accounts: ACCOUNTS } }),
    "/v2/agents/claude-acp/accounts/anthropic-team/models": () => ({ body: { ...TEAM_MODELS, defaults: teamDefaults } }),
    "/v2/keys": () => (isKeysBroken ? { status: 500, body: { error: "The keychain did not answer" } } : { body: { keys: listedKeys } }),
    "/v2/storage": () => ({ body: STORAGE }),
  });
  await page.route(
    (url) => url.pathname === "/v2/agents/claude-acp/defaults",
    async (route) => {
      const sent = route.request().postDataJSON();
      teamDefaults = Object.fromEntries(Object.entries(sent).filter(([, value]) => value !== null));
      await route.fulfill({ json: { defaults: teamDefaults } });
    },
  );
  const settings = settingsOf(page);

  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect(section(settings, "About").getByRole("button", { name: "Update Goblins", exact: true })).toBeVisible();
  await expect(navRow(settings, "About")).toHaveAccessibleName("About, update waiting");
  await expect(navRow(settings, "About")).toHaveAttribute("aria-current", "page");
  await bothThemes(page, "settings-about-update-desktop");

  for (const group of ["Preferences", "Agents", "Projects", "This computer"]) await expect(settings.getByRole("navigation").getByRole("group", { name: group, exact: true })).toBeVisible();

  await navRow(settings, "General").focus();
  await page.keyboard.press("ArrowDown");
  assert.equal(await focusedName(page), "Alerts");
  await page.keyboard.press("ArrowDown");
  assert.equal(await focusedName(page), "Agents", "an arrow crosses from one group to the next");
  await page.keyboard.press("ArrowUp");
  assert.equal(await focusedName(page), "Alerts");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  const agents = section(settings, "Agents");
  await expect(agents.getByRole("heading", { name: "Agents", exact: true })).toBeVisible();

  await expect(agents.getByRole("group", { name: "Claude Code", exact: true }).getByText("team@atlas.example", { exact: true })).toBeVisible();
  assert.deepEqual(await agents.locator("[data-setting^='agent:']").evaluateAll((rows) => rows.map((row) => row.getAttribute("aria-label"))), ["Claude Code", "Codex", "Pi", "Gemini CLI"]);
  await expect(agents.getByRole("button", { name: "Sign in dana@atlas.example", exact: true }), "a signed-out account carries the sign-in").toBeVisible();
  await expect(agents.getByRole("button", { name: "Sign in Codex", exact: true }), "so its agent does not offer it twice").toHaveCount(0);
  await bothThemes(page, "settings-agents-desktop");

  const teamAccount = agents.getByRole("button", { name: /team@atlas\.example/ });
  await teamAccount.click();
  const models = agents.getByRole("radiogroup", { name: "Models", exact: true });
  const sonnet = models.getByRole("radio", { name: /^Claude Sonnet 5\.5/ });
  await expect(sonnet).toContainText("1M context, $3 in, $15 out");
  await expect(models.getByRole("radio", { name: "Default (recommended)", exact: true }), "a model the price list does not name shows no figure").toBeVisible();
  await expect(agents.getByText("Per million tokens, models.dev, Dec 11", { exact: true })).toBeVisible();
  await expect(agents.getByRole("group", { name: "Model", exact: true }).getByText("Agent's own", { exact: true })).toBeVisible();
  await expect(agents.getByRole("radiogroup", { name: "Efforts", exact: true }).getByRole("radio"), "only an effort a goblin can be started at is offered").toHaveText(["Low", "High"]);
  const efforts = agents.getByRole("radiogroup", { name: "Efforts", exact: true });
  const saveDefault = async (control, expected) => {
    const saved = page.waitForResponse((response) => response.url().endsWith("/v2/agents/claude-acp/defaults") && response.request().method() === "POST", { timeout: 10_000 });
    await control.click();
    expect((await saved).request().postDataJSON()).toEqual(expected);
  };
  const high = efforts.getByRole("radio", { name: "High", exact: true });
  const recommended = models.getByRole("radio", { name: "Default (recommended)", exact: true });
  await saveDefault(high, { model: "default", effort: "high" });
  await expect(recommended).toHaveAttribute("aria-checked", "true");
  await saveDefault(sonnet, { model: "sonnet", effort: null });
  await expect(sonnet).toHaveAttribute("aria-checked", "true");
  await expect(efforts, "no effort is offered beside a model the agent did not confirm levels for").toHaveCount(0);
  await expect(agents.getByText("The agent reported effort levels only for Default (recommended)", { exact: true })).toBeVisible();
  await saveDefault(agents.getByRole("button", { name: "Reset Model", exact: true }), { model: null, effort: null });
  await expect(sonnet).toHaveAttribute("aria-checked", "false");
  await saveDefault(recommended, { model: "default", effort: null });
  await saveDefault(high, { model: "default", effort: "high" });
  await expect(agents.getByRole("group", { name: "Effort", exact: true }).getByText("High", { exact: true })).toBeVisible();
  await sonnet.scrollIntoViewIfNeeded();
  await bothThemes(page, "settings-agent-models-desktop");
  await teamAccount.click();

  await agents.getByRole("button", { name: "More agents", exact: true }).click();
  await expect(agents.getByRole("button", { name: "Install OpenCode", exact: true })).toBeVisible();
  await expect(agents.getByText("1.2.0, install failed", { exact: true })).toBeVisible();
  await expect(agents.getByText(/Goose|no build|download stopped/)).toHaveCount(0);
  await agents.getByRole("textbox", { name: "Search agents", exact: true }).fill("qwen");
  await expect(agents.getByRole("button", { name: /^Install / })).toHaveCount(1);
  await agents.getByRole("textbox", { name: "Search agents", exact: true }).fill("");
  await agents.getByRole("button", { name: "Install OpenCode", exact: true }).scrollIntoViewIfNeeded();
  await bothThemes(page, "settings-more-agents-desktop");
  await agents.getByRole("button", { name: "More agents", exact: true }).click();

  await navRow(settings, "Agents").focus();
  await page.keyboard.press("/");
  const search = settings.getByRole("textbox", { name: "Search settings", exact: true });
  await expect(search).toBeFocused();
  await page.keyboard.type("light");
  await expect(settings.getByRole("group", { name: "Search results", exact: true }).getByRole("button")).toHaveText(["ThemeGeneral"]);
  await bothThemes(page, "settings-search-desktop");
  await page.keyboard.press("Enter");
  await expect(section(settings, "General")).toBeVisible();
  await expect.poll(() => focusedSetting(page), { message: "the found row holds focus" }).toBe("theme");

  await search.fill("qwen");
  await page.keyboard.press("ArrowDown");
  assert.match(await focusedName(page), /^Qwen Code/);
  await page.keyboard.press("Enter");
  await expect.poll(() => focusedSetting(page), { message: "an agent behind More agents is shown with it open" }).toBe("agent:qwen-code");
  await expect(section(settings, "Agents").getByRole("button", { name: "Install Qwen Code", exact: true })).toBeInViewport();
  await search.fill("zzz");
  await expect(settings.getByText("Nothing matches", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(search).toHaveValue("");

  await navRow(settings, "Keys").click();
  const keys = section(settings, "Keys");
  await expect(keys.getByRole("alert")).toContainText("The keychain did not answer");
  await bothThemes(page, "settings-failed-section-desktop");
  await navRow(settings, "Agents").click();
  await expect(section(settings, "Agents").getByText("2.1.228, plan, ready", { exact: true }), "one failed section blanks no other").toBeVisible();
  await navRow(settings, "Keys").click();
  isKeysBroken = false;
  await keys.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(keys.getByRole("button", { name: "Add key for ElevenLabs", exact: true })).toBeVisible();

  for (const key of KEYS) {
    await expect(keys.locator(`[data-setting="key:${key.provider}"]`)).toContainText(`Only a spending limit on this key at ${key.provider_name} caps what you pay`);
  }
  await expect(keys.locator('[data-setting="key:elevenlabs"]').getByRole("alert")).toHaveText(KEYS[1].failure);
  await expect(keys.getByRole("alert")).toHaveCount(1);
  await bothThemes(page, "settings-keys-desktop");

  const router = keys.locator('[data-setting="key:openrouter"]');
  await page.route("**/v2/keys/openrouter", async (route) => {
    fixture.failedOnPurpose.add(route.request().url());
    listedKeys = [{ ...KEYS[0], failure: KEYS[1].failure }, KEYS[1]];
    await route.fulfill({ status: 500, json: { error: "Write refused" } });
  });
  await router.getByRole("button", { name: "Replace OpenRouter key" }).click();
  await router.getByLabel("OpenRouter key", { exact: true }).fill(["example", "replacement"].join("-"));
  await router.getByRole("button", { name: "Save" }).click();
  await expect(router.getByRole("alert")).toHaveText(KEYS[1].failure);
  await router.getByRole("button", { name: "Cancel" }).click();
  await expect(router.getByRole("alert")).toHaveText(KEYS[1].failure);

  await navRow(settings, "Storage").click();
  const storage = section(settings, "Storage");
  await expect(storage.getByText("Rebuildable data is cleared past this", { exact: true })).toBeVisible();
  await expect(storage.getByRole("button", { name: "Reset Storage limit", exact: true }), "a limit other than the shipped one can be put back").toBeVisible();
  await picture(page, "settings-storage-desktop-night");

  const archive = storage.getByRole("group", { name: "Archived chats", exact: true });
  const rows = archive.getByRole("button", { name: /^(Chat in atlas|CEO chat)/ });
  await expect(rows, "archived chats and CEO turns are listed newest first").toHaveText([/^Chat in atlas/, /^CEO chat/]);
  await rows.first().click();
  await expect(archive.getByRole("list", { name: "Messages", exact: true }).getByText(ARCHIVED_MESSAGE, { exact: true })).toBeVisible();
  await expect(archive.getByRole("group", { name: "Reply", exact: true }).getByText(ARCHIVED_REPLY, { exact: true })).toBeVisible();
  await expect(archive.getByRole("textbox"), "an archived chat is read only").toHaveCount(0);
  await picture(page, "settings-archived-chat-desktop-night");
  const deleteThrough = archive.getByRole("button", { name: "Delete archive through February 2025", exact: true });
  await deleteThrough.click();
  const confirm = archive.getByRole("group", { name: "Confirm delete", exact: true });
  await expect(confirm.getByText("Every chat, CEO turn and quest archived in February 2025 or earlier goes for good", { exact: true })).toBeVisible();
  await confirm.getByRole("button", { name: "Cancel", exact: true }).click();
  assert.deepEqual(archived.archive.deletions, [], "nothing is deleted before the confirmation");
  await deleteThrough.click();
  await confirm.getByRole("button", { name: "Delete forever", exact: true }).click();
  await expect(archive.getByText("No archived chats", { exact: true })).toBeVisible();
  assert.deepEqual(archived.archive.deletions.map((deletion) => deletion.through_month), ["2025-02"], "one confirmed delete names the opened item's month");

  const backupGroup = storage.getByRole("group", { name: "Backup", exact: true });
  const backUp = backupGroup.getByRole("group", { name: "Back up", exact: true }).getByRole("button", { name: "Back up", exact: true });
  const backupFolder = backupGroup.getByRole("textbox", { name: "Backup folder", exact: true });
  await expect(backUp, "nothing is backed up before a folder is named").toBeDisabled();
  await backupFolder.fill(`${BACKUP_STATE_DIR}/inside`);
  await expect(backupGroup.getByText("Outside Goblins data", { exact: true })).toBeVisible();
  await expect(backUp, "a folder inside the engine data is refused before it is sent").toBeDisabled();
  await backupFolder.fill("/media/disk/goblins backup");
  await backUp.click();
  await expect(backupGroup.getByText("Backed up 14 MB in /media/disk/goblins backup", { exact: true })).toBeVisible();
  assert.deepEqual(backedUp.backup.taken.map((taken) => taken.path), ["/media/disk/goblins backup"], "one press sends one backup to the named folder");
  await expect(backupGroup.getByLabel("Restore command", { exact: true })).toHaveText(`goblinsd --state-dir ${BACKUP_STATE_DIR} restore --from '/media/disk/goblins backup'`);
  const uninstallCommand = backupGroup.getByLabel("Uninstall command", { exact: true });
  await expect(uninstallCommand).toHaveText(`goblinsd --state-dir ${BACKUP_STATE_DIR} uninstall --backup <new backup folder> --confirm`);
  await expect(backupGroup.getByText("all engine data stays; --remove-data removes what the backup holds", { exact: true })).toBeVisible();
  await backupGroup.getByRole("checkbox", { name: "Remove data", exact: true }).click();
  await expect(backupGroup.getByText(backedUp.unlanded, { exact: true }), "unlanded work is listed as kept").toBeVisible();
  await expect(backupGroup.getByText("it holds commits that have not landed in its project", { exact: true })).toBeVisible();
  await backupGroup.getByRole("textbox", { name: "Uninstall backup folder", exact: true }).fill("/media/disk/before-uninstall");
  await expect(uninstallCommand).toHaveText(`goblinsd --state-dir ${BACKUP_STATE_DIR} uninstall --remove-data --backup /media/disk/before-uninstall --confirm`);
  assert.deepEqual(backedUp.backup.plans, [false, true], "the plan is read again with the engine data");
  await picture(page, "settings-backup-desktop-night");

  await navRow(settings, "Diagnostics").click();
  const diagnostics = section(settings, "Diagnostics");
  const checks = diagnostics.getByRole("list", { name: "Checks", exact: true }).getByRole("listitem");
  await expect(checks, "one row for each check the doctor reports and one for each project").toHaveCount(7);
  for (const line of ["0.1.0, linux x86_64", "needs herdr-core 0.1.23", "9.6 GB free of 16 GB", "120 GB free", "systemd-run is not on this computer", "not set up", "routes to claude-code"]) {
    await expect(diagnostics.getByText(line, { exact: true })).toBeVisible();
  }
  await expect(checks.filter({ hasText: "routes to claude-code" }).getByText("Atlas", { exact: true }), "a project row carries the project's name, not its id").toBeVisible();
  await expect(checks.filter({ hasText: "Engine" }).getByRole("img", { name: "passed", exact: true })).toBeVisible();
  await expect(checks.filter({ hasText: "Dictation" }).getByRole("img", { name: "not run", exact: true }), "a check the engine did not run is never shown as passed").toBeVisible();
  const rechecked = page.waitForRequest((request) => new URL(request.url()).pathname === "/v2/doctor");
  await diagnostics.getByRole("button", { name: "Check again", exact: true }).click();
  await rechecked;
  await expect(checks).toHaveCount(7);
  await bothThemes(page, "settings-diagnostics-desktop");
  await navRow(settings, "General").click();
  const quiet = section(settings, "General").getByRole("checkbox", { name: "Quiet shows", exact: true });
  await expect(section(settings, "General").getByRole("button", { name: /^Reset / })).toHaveCount(0);
  await quiet.click();
  await expect(quiet).toHaveAttribute("aria-checked", "true");
  await section(settings, "General").getByRole("button", { name: "Reset Quiet shows", exact: true }).click();
  await expect(quiet).toHaveAttribute("aria-checked", "false");
  const general = section(settings, "General");
  const sendKey = general.getByRole("radiogroup", { name: "Send key", exact: true });
  const during = general.getByRole("radiogroup", { name: "Follow-ups", exact: true });
  await expect(sendKey.getByRole("radio", { name: "Enter", exact: true })).toHaveAttribute("aria-checked", "true");
  await expect(during.getByRole("radio", { name: "Queue", exact: true })).toHaveAttribute("aria-checked", "true");
  await expect(general.getByText("Normal", { exact: true })).toBeVisible();
  await sendKey.getByRole("radio", { name: "Ctrl Enter", exact: true }).click();
  await during.getByRole("radio", { name: "Send now", exact: true }).click();
  await general.getByRole("button", { name: "Larger text", exact: true }).click();
  await expect(general.getByText("Large", { exact: true })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-text-zoom", "1");
  for (const name of ["Send key", "Follow-ups", "Text size"]) await expect(general.getByRole("button", { name: `Reset ${name}`, exact: true })).toBeVisible();
  assert.deepEqual(await page.evaluate(() => [localStorage.getItem("goblins-send-key"), localStorage.getItem("goblins-follow-up")]), ["ctrl-enter", "now"]);
  await bothThemes(page, "settings-general-desktop");
  for (const name of ["Send key", "Follow-ups", "Text size"]) await general.getByRole("button", { name: `Reset ${name}`, exact: true }).click();
  await expect(sendKey.getByRole("radio", { name: "Enter", exact: true })).toHaveAttribute("aria-checked", "true");
  await expect(during.getByRole("radio", { name: "Queue", exact: true })).toHaveAttribute("aria-checked", "true");
  await expect(page.locator("html")).not.toHaveAttribute("data-text-zoom", /./);
  await expect(general.getByRole("button", { name: /^Reset / })).toHaveCount(0);
  await navRow(settings, "Decision model").click();
  const decisions = section(settings, "Decision model");
  for (const line of ["A small model helps sort new work", "The model that sorts each item", "The most calls in 24 hours", "The highest price per million tokens"]) {
    await expect(decisions.getByText(line, { exact: true })).toBeVisible();
  }
  await expect(decisions.getByRole("button", { name: "Reset Daily cap", exact: true }), "the shipped cap has nothing to go back to").toHaveCount(0);
  await expect(decisions.getByRole("button", { name: "Reset Model", exact: true }), "nor has an automatic model").toHaveCount(0);
  await decisions.getByRole("button", { name: "Raise cap", exact: true }).click();
  await expect(decisions.getByText(/^\d+ of 500 calls$/)).toBeVisible();
  await bothThemes(page, "settings-decision-model-desktop");
  await decisions.getByRole("button", { name: "Reset Daily cap", exact: true }).click();
  await expect(decisions.getByText(/^\d+ of 200 calls$/)).toBeVisible();
  await expect(decisions.getByRole("button", { name: "Reset Daily cap", exact: true })).toHaveCount(0);

  await navRow(settings, "Playbooks").click();
  await closeTile(settings);
  await expect(settings).toHaveCount(0);
  await openFromSidebar(page);
  await expect(section(settings, "Playbooks")).toBeVisible();
  await page.reload();
  await expect(section(settings, "Playbooks")).toBeVisible();

  await closeTile(settings);
  await crewOf(page).getByRole("button", { name: "Search", exact: true }).click();
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("keys");
  await launcher.getByRole("button", { name: /^Settings\s*Keys$/ }).click();
  await expect(section(settings, "Keys")).toBeVisible();

  await page.setViewportSize(NARROW);
  await expect(section(settings, "Keys")).toBeVisible();
  await expect(settings.getByRole("navigation")).toBeHidden();
  await bothThemes(page, "settings-narrow-section");
  await settings.getByRole("button", { name: /^Settings\s*Back$/ }).click();
  await expect(navRow(settings, "Keys"), "back leaves focus on the section it came from").toBeFocused();
  await expect(settings.getByRole("heading", { name: "Keys", exact: true })).toBeHidden();
  await bothThemes(page, "settings-narrow-list");
  await navRow(settings, "Agents").press("Enter");
  await expect(section(settings, "Agents").getByRole("heading", { name: "Agents", exact: true }), "a covering section takes focus").toBeFocused();
  await bothThemes(page, "settings-narrow-agents");
  await page.keyboard.press("/");
  await expect(settings.getByRole("textbox", { name: "Search settings", exact: true }), "slash from a covered list goes back to it").toBeFocused();

  await page.setViewportSize(PHONE);
  await expect(crewOf(page)).toHaveCount(0);
  await settings.getByRole("navigation").waitFor();
  await bothThemes(page, "settings-phone-list");
  await navRow(settings, "Keys").press("Enter");
  await expect(section(settings, "Keys").getByRole("heading", { name: "Keys", exact: true })).toBeFocused();
  await bothThemes(page, "settings-phone-keys");
  await settings.getByRole("button", { name: /^Settings\s*Back$/ }).click();
  await navRow(settings, "Agents").click();
  await expect(section(settings, "Agents").getByText("2.1.228, plan, ready", { exact: true })).toBeVisible();
  await bothThemes(page, "settings-phone-agents");
  await settings.getByRole("button", { name: /^Settings\s*Back$/ }).click();
  await navRow(settings, "About").click();
  await bothThemes(page, "settings-phone-about-update");

  await page.emulateMedia({ reducedMotion: "reduce" });
  assert.equal(await page.evaluate(() => document.getAnimations().filter((animation) => animation.playState === "running").length), 0, "nothing moves with reduced motion");
  await page.context().close();

  const bare = workshop();
  bare.catalog.document.mcp_servers = [];
  addProjectFiles(bare);
  bare.changes.set("atlas", { head: "4f2a91c8d0b6e3a17c55e2f09b8d4a6e1c3b7f20", branch: "main", summary: "", diff: "", truncated: false });
  servePhone(bare, { origin: null, devices: [] });
  const empty = await openPage(bare, {
    "/v2/keys": () => ({ body: { keys: [] } }),
    "/v2/usage": () => ({ body: { month: new Date().toISOString().slice(0, 7), plans: [], keys: [] } }),
    "/v2/usage/contexts": () => ({ body: { contexts: [] } }),
  });
  const launch = empty.getByRole("region", { name: "New tile", exact: true });
  const openLauncher = async () => {
    if ((await crewOf(empty).count()) > 0) await crewOf(empty).getByRole("button", { name: "Search", exact: true }).click();
    else await empty.getByRole("button", { name: "New tile", exact: true }).first().click();
  };

  async function expectEmpty(scope, line, button) {
    const state = scope.locator('[data-feature="empty-state"]');
    await expect(state.getByRole("heading", { name: line, exact: true })).toBeVisible();
    await expect(state.locator("img")).toHaveCount(1);
    await expect(state.locator("p")).toHaveCount(0);
    const buttons = state.getByRole("button").filter({ hasNot: empty.locator("svg") });
    await expect(buttons).toHaveText([button]);
    const middle = await state.evaluate((node) => {
      const outer = node.getBoundingClientRect();
      const heading = node.querySelector("h3").getBoundingClientRect();
      return { x: Math.abs(heading.x + heading.width / 2 - (outer.x + outer.width / 2)), height: outer.height };
    });
    assert.ok(middle.x < 2, `${line}: centred`);
    assert.ok(middle.height > 200, `${line}: it fills its panel`);
  }

  const PANELS = [
    { name: "crew", tool: "Goblin", line: "Your crew works here", button: "New quest" },
    { name: "quests", tool: "Quests", line: "Quests appear here", button: "New quest" },
    { name: "usage", tool: "Usage", line: "Usage shows here", button: "New quest" },
    { name: "connections", tool: "Connections", line: "Connections live here", button: "Classic workspace" },
    { name: "command-center", tool: "Command Center", line: "Decisions wait here", button: "Open crew" },
    { name: "terminals", tool: "Terminal", line: "Terminals open here", button: "Open terminal" },
    { name: "files", tool: "Files", project: "Atlas", line: "Files open here", button: "Find file", isDetailPane: true },
    { name: "git", tool: "Git", section: "Changes", project: "Atlas", line: "Changes show here", button: "Open files", isDetailPane: true },
  ];
  for (const panel of PANELS) {
    await empty.setViewportSize(DESKTOP);
    await openLauncher();
    await launch.getByRole("button", { name: panel.tool, exact: true }).click();
    const tile = empty.locator("[data-tile-id]");
    if (panel.section) {
      await tile.getByRole("button", { name: "Section: Pull requests", exact: true }).click();
      await empty.getByRole("menuitemradio", { name: panel.section, exact: true }).click();
    }
    if (panel.project) await tile.getByRole("button", { name: new RegExp(`^${panel.project} `) }).click();
    await expectEmpty(tile, panel.line, panel.button);
    await bothThemes(empty, `empty-${panel.name}-desktop`);
    if (!panel.isDetailPane) {
      await empty.setViewportSize(NARROW);
      await expectEmpty(tile, panel.line, panel.button);
      await picture(empty, `empty-${panel.name}-narrow`);
      await empty.setViewportSize(PHONE);
      await expect(crewOf(empty)).toHaveCount(0);
      await picture(empty, `empty-${panel.name}-phone`);
      await empty.setViewportSize(DESKTOP);
      if (panel.name === "command-center") {
        await tile.getByRole("button", { name: panel.button, exact: true }).click();
        const crew = empty.locator('[data-tile-id][data-feature="crew"]');
        await expect(crew.getByRole("heading", { name: "Your crew works here" })).toBeVisible();
        await closeTile(crew);
      }
      await tile.getByRole("button", { name: "Back", exact: true }).click();
      await expect(launch.getByRole("textbox", { name: "Search", exact: true })).toBeVisible();
    } else {
      await tile.getByRole("button", { name: panel.button, exact: true }).click();
      const search = empty.getByRole("textbox", { name: "Search files", exact: true });
      if (panel.name === "files") await expect(search).toBeFocused();
      else {
        await expect(search).toBeVisible();
        await closeTile(empty.locator('[data-tile-id][data-feature="files"]'));
      }
      await tile.getByRole("button", { name: "Back", exact: true }).click();
      await expect(tile.getByRole("button", { name: /^Atlas / })).toBeVisible();
    }
    await closeTile(empty.locator("[data-tile-id]"));
    await expect(empty.locator("[data-tile-id]")).toHaveCount(0);
  }

  await openLauncher();
  await launch.getByRole("button", { name: "Goblin", exact: true }).click();
  await empty.locator("[data-tile-id]").getByRole("button", { name: "New quest", exact: true }).press("Enter");
  await expect(empty.getByRole("textbox", { name: /^Tell the CEO/ })).toBeFocused();
  await closeTile(empty.locator("[data-tile-id]"));

  await openFromSidebar(empty);
  await navRow(settingsOf(empty), "Phone").click();
  await expectEmpty(settingsOf(empty), "Your phone connects here", "Set up");
  await bothThemes(empty, "empty-phone-section-desktop");
  await empty.setViewportSize(NARROW);
  await expectEmpty(settingsOf(empty), "Your phone connects here", "Set up");
  await picture(empty, "empty-phone-section-narrow");
  await empty.setViewportSize(PHONE);
  await expect(crewOf(empty)).toHaveCount(0);
  await expectEmpty(settingsOf(empty), "Your phone connects here", "Set up");
  await picture(empty, "empty-phone-section-phone");
  await empty.setViewportSize(DESKTOP);

  for (const [name, line, button] of [["Connectors", "Connections live here", "Open connections"], ["Keys", "Keys live here", "Open agents"], ["Playbooks", "Playbooks save here", "New quest"]]) {
    await navRow(settingsOf(empty), name).click();
    await expectEmpty(settingsOf(empty), line, button);
    await picture(empty, `empty-settings-${name.toLowerCase()}-desktop-night`);
    if (name === "Keys") {
      await settingsOf(empty).getByRole("button", { name: button, exact: true }).click();
      await expect(section(settingsOf(empty), "Agents")).toBeVisible();
    }
    if (name === "Playbooks") {
      await settingsOf(empty).getByRole("button", { name: button, exact: true }).click();
      await expect(empty.getByRole("textbox", { name: /^Tell the CEO/ })).toBeFocused();
    }
  }
  await empty.context().close();

  assert.deepEqual(errors, []);
  console.log(
    "Settings browser check passed against the fixture controller: the update notice opens About, which the list marks; the sections sit in four groups under a search field, arrows move through them and slash takes the field; Claude Code, Codex and Pi come first with their accounts beneath, More agents offers only what can be installed here with no engine reason, a synonym or an agent's name opens its section with the row in view; a failed section says so and retries alone; Diagnostics shows each check the engine's doctor reports with its state and reads it again on a press; each setting is a row with its one line, and a changed one, the decision model's cap among them, goes back to its default; the open section survives closing the tile and a reload; the launcher opens the section a search names; a narrow tile and a phone show the list first and a section over it with a back arrow; every empty panel is a goblin, one line and one button in the middle, with the way back to the launcher, in both themes at desktop, narrow and phone width.",
  );
} finally {
  await browser.close();
}
