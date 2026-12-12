import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { chromium } from "@playwright/test";
import { openSettingsSection } from "./fixture-controller.mjs";

const dist = new URL("../dist/", import.meta.url);
const types = {
  js: "text/javascript",
  html: "text/html",
  css: "text/css",
  png: "image/png",
  jpg: "image/jpeg",
  webp: "image/webp",
  svg: "image/svg+xml",
  woff2: "font/woff2",
};
const server = createServer(async (req, res) => {
  const path = new URL(req.url, "http://localhost").pathname.slice(1) || "index.html";
  try {
    const url = new URL(path, dist);
    assert.ok(url.href.startsWith(dist.href));
    const data = await readFile(url);
    res.writeHead(200, { "Content-Type": types[path.split(".").pop()] || "application/octet-stream" });
    res.end(data);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

const SETTINGS_SECTION = 'section[aria-labelledby="settings-heading"]';
const QUESTS_SECTION = 'section[aria-labelledby="quests-heading"]';
const TERMINAL_SECTION = 'section[aria-labelledby="terminal-heading"]';
const BROWSER_SECTION = 'section[aria-labelledby="browser-heading"]';
const CONNECTIONS_SECTION = 'section[aria-labelledby="connections-heading"]';
const FILES_SECTION = 'section[aria-labelledby="files-heading"]';
const GIT_SECTION = 'section[aria-labelledby="git-heading"]';
const MERGE_TRAIN_SECTION = 'section[aria-labelledby="merge-train-heading"]';
/** A fictional key. It must never leave the field it is typed into. */
const TYPED_SECRET = "example-value-typed-in-the-test";

function inspectGallery(rootSelector) {
  const root = document.querySelector(rootSelector);
  const everything = [...root.querySelectorAll("*")];
  const describe = (element) => `${element.tagName.toLowerCase()}.${String(element.className).slice(0, 60)}:${(element.textContent ?? "").trim().slice(0, 30)}`;

  const unnamedButtons = [...root.querySelectorAll("button")]
    .filter((button) => !(button.getAttribute("aria-label") || button.textContent.trim() || button.getAttribute("title")))
    .map(describe);

  const smallText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => parseFloat(getComputedStyle(element).fontSize) < 12)
    .map(describe);

  const smallFields = [...root.querySelectorAll("input")].filter((input) => parseFloat(getComputedStyle(input).fontSize) < 12).map(describe);

  const smallPixelText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => getComputedStyle(element).fontFamily.includes("Pixelify") && parseFloat(getComputedStyle(element).fontSize) < 18)
    .map(describe);

  const isBox = (element) => {
    if (element.hasAttribute("data-frame")) return true;
    const style = getComputedStyle(element);
    return ["Top", "Right", "Bottom", "Left"].filter((side) => parseFloat(style[`border${side}Width`]) > 0 && style[`border${side}Style`] !== "none" && style[`border${side}Color`] !== "rgba(0, 0, 0, 0)").length >= 3;
  };
  const nestedBorders = everything
    .filter((element) => !element.hasAttribute("data-keycap") && isBox(element))
    .filter((element) => {
      for (let ancestor = element.parentElement; ancestor && ancestor !== root; ancestor = ancestor.parentElement) {
        if (isBox(ancestor)) return true;
      }
      return false;
    })
    .map(describe);

  const clippedText = everything
    .filter((element) => element.children.length === 0 && element.textContent.trim())
    .filter((element) => getComputedStyle(element).overflowX !== "visible" && element.scrollWidth > element.clientWidth + 1)
    .map(describe);

  const brokenImages = [...root.querySelectorAll("img")].filter((image) => !image.complete || image.naturalWidth === 0).map((image) => image.src);

  return { unnamedButtons, smallText, smallFields, smallPixelText, nestedBorders, clippedText, brokenImages };
}

/** Elements that reach past the right edge of the root, which a phone would cut off or scroll sideways. */
function overflowing(rootSelector) {
  const root = document.querySelector(rootSelector);
  const edge = root.getBoundingClientRect().right + 1;
  return [...root.querySelectorAll("*")]
    .filter((element) => element.getBoundingClientRect().width > 0 && element.getBoundingClientRect().right > edge)
    .map((element) => `${element.tagName.toLowerCase()}.${String(element.className).slice(0, 60)}:${(element.textContent ?? "").trim().slice(0, 30)}`);
}

async function assertClean(page, rootSelector, label) {
  const found = await page.evaluate(inspectGallery, rootSelector);
  for (const [rule, offenders] of Object.entries(found)) {
    assert.deepEqual(offenders, [], `${label}: ${rule}`);
  }
}

async function assertShown(scope, texts, label) {
  for (const text of texts) {
    assert.ok(await scope.getByText(text, { exact: true }).first().isVisible(), `${label}: "${text}" is not shown`);
  }
}

async function assertNamed(scope, role, names, label) {
  for (const name of names) {
    assert.ok(await scope.getByRole(role, { name, exact: true }).first().isVisible(), `${label}: no ${role} named "${name}"`);
  }
}

/** The key content of every Settings, Usage and Help scene and state. */
async function assertSettingsContent(page, label) {
  const section = page.locator(SETTINGS_SECTION);
  const scene = (title) => section.locator(`div:has(> h3:text-is("${title}"))`).first();
  const state = (name) => section.getByRole("group", { name, exact: true });

  const settings = scene("Settings and Help").getByRole("region", { name: "Settings", exact: true });
  const openSection = async (name) => {
    await openSettingsSection(settings, name);
    return settings.getByRole("group", { name, exact: true });
  };
  const agents = await openSection("Agents");
  await assertShown(
    agents,
    ["Claude Code", "team@atlas.example", "Max plan, 62% of week, resets Thursday", "Max plan, limit reached until Thursday", "Plus plan, 38% of week, resets Dec 18", "per use, $18.40 of $50. Only a spending limit on this key at OpenRouter caps what you pay.", "2.1.228, plan, ready", "0.9.1, waiting", "More agents"],
    label,
  );
  assert.equal(await agents.getByText("dana@atlas.example", { exact: true }).count(), 3, `${label}: one account per provider for dana`);
  assert.equal(await agents.getByRole("button", { name: "Add an account" }).count(), 0, `${label}: an agent signs in as one account in this build, so no second one is offered`);
  await assertNamed(agents, "img", ["limit reached", "signed in"], label);
  const keys = await openSection("Keys");
  await assertShown(keys, ["goblins-main ********, changed Dec 3, images and routing. Only a spending limit on this key at OpenRouter caps what you pay.", "no key, voices. Only a spending limit on this key at ElevenLabs caps what you pay."], label);
  await assertNamed(keys, "button", ["Replace OpenRouter key", "Remove OpenRouter key", "Add key for ElevenLabs"], label);
  const about = await openSection("About");
  await assertShown(about, ["Goblins 2.0.0", "2.0.1 is ready, faster tile resize, needs a restart", "What's new", "Help", "Classic workspace"], label);
  await assertNamed(about, "button", ["Update all", "Update Goblins"], label);
  await assertNamed(about, "checkbox", ["Auto update"], label);
  await assertShown(await openSection("Playbooks"), ["5 stages, deep checking"], label);
  const storage = await openSection("Storage");
  await assertShown(storage, ["20 GB", "Rebuildable data is cleared past this"], label);
  await assertNamed(storage, "button", ["Lower limit", "Raise limit", "Clear now"], label);
  await openSection("Agents");

  const help = scene("Settings and Help").getByRole("region", { name: "Help", exact: true });
  await assertNamed(help, "textbox", ["Ask the CEO"], label);
  await assertShown(
    help,
    ["Start tour", "The CEO", "Quests", "Goblins", "Command Center", "Away", "Give the CEO a quest", "Answer a card", "Go away", "Open a tile", "Open anything", "Swap tiles", "Ask first or Away", "Send", "Send now", "Stop a goblin", "Interrupt a goblin", "Earlier messages", "Mention goblins or files", "Run a command", "Hold to dictate", "Larger text", "Smaller text", "Leave a page you drive"],
    label,
  );
  await assertShown(state("Help: no CEO to ask"), ["The CEO", "Away"], label);
  assert.equal(await state("Help: no CEO to ask").getByText("Start tour", { exact: true }).count(), 0, `${label}: no tour while there is no CEO`);
  assert.deepEqual(await help.locator("kbd").allTextContents(), ["Ctrl", "K", "Alt", "Shift", "Arrows", "Shift", "Tab", "Enter", "Ctrl", "Enter", "Esc", "Ctrl", "C", "Up", "@", "!", "Ctrl", "Shift", "Space", "Ctrl", "+", "Ctrl", "-", "F8"], `${label}: the keys worth knowing`);

  const usage = scene("Usage").getByRole("region", { name: "Usage", exact: true });
  await assertShown(usage, ["December", "$24.40", "spent this month", "62% of week", "until Thursday", "until Dec 18", "$18.40 of $50", "412 min, $3.30", "338 min, $2.70", "Pip, 843K of 1M"], label);
  await assertNamed(
    usage,
    "img",
    [
      "Plans: dana 62% of week, team until Thursday, dana until Dec 18",
      "Per use: goblins-main $18.40 of $50",
      "GitHub Actions: atlas 412 min, $3.30, shop-api 338 min, $2.70",
      "Context 84% full",
      "Context 91% full",
    ],
    label,
  );
  const context = scene("Usage").getByRole("region", { name: "Login tests", exact: true });
  await assertShown(context, ["84%", "843K of 1M", "90%", "compacts at"], label);
  await assertNamed(context, "img", ["What fills the context of Login tests: Messages 772K, Tools 47K, System 11K, Skills 10K, Memory 3K, Free 157K"], label);
  await assertNamed(context, "button", ["Compact now"], label);

  const spend = scene("Spend warning");
  await assertShown(spend, ["Pi would start on your OpenRouter key, which OpenRouter charges for every token.", "GLM 5.4, $1.40 in and $4.40 out per million tokens, OpenRouter's public model list, Dec 8", "acme/new-model, price unknown", "Allow covers this quest with this agent, key and model"], label);
  await assertNamed(spend, "button", ["Allow", "Decline"], label);
  assert.equal(await spend.getByRole("textbox").count(), 1, `${label}: the only field in the spend scene is the CEO's composer, so nothing can be typed to allow a spend`);

  const list = state("Settings: the list");
  await assertNamed(list, "heading", ["Preferences", "Agents", "Projects", "This computer"], label);
  await assertNamed(list, "button", ["General", "Alerts", "Agents", "CEO", "Keys", "Decision model", "Variables", "Connectors", "Playbooks", "Phone", "Storage", "Diagnostics", "About, update waiting"], label);
  await assertNamed(list, "textbox", ["Search settings"], label);
  await assertShown(state("Settings: general"), ["The colors the app is drawn in", "Keeps goblin work out of the CEO chat"], label);
  await assertNamed(state("Settings: general"), "radio", ["Night", "Light"], label);
  await assertNamed(state("Settings: general"), "checkbox", ["Quiet shows"], label);
  for (const [name, heading, button] of [
    ["no CEO", "Your CEO runs here", "Set up"],
    ["no keys", "Keys live here", null],
    ["no connectors", "Connections live here", "Open connections"],
    ["no playbooks", "Playbooks save here", null],
  ]) {
    const shown = state(`Settings: ${name}`);
    await assertNamed(shown, "heading", [heading], label);
    if (button) await assertNamed(shown, "button", [button], label);
    else assert.equal(await shown.locator('[data-feature="empty-state"] button').count(), 0, `${label}: ${name} offers no button`);
  }
  await assertShown(state("Settings: diagnostics"), ["0.1.0, linux x86_64", "needs herdr-core 0.1.23", "9.6 GB free of 16 GB", "not set up", "routes to claude-code", "no agent fits"], label);
  await assertNamed(state("Settings: diagnostics"), "img", ["passed", "not run", "failed"], label);
  for (const reducedMotion of ["no-preference", "reduce"]) {
    await page.emulateMedia({ reducedMotion });
    for (const [name, count] of [["Settings: loading", 1], ["Usage: loading", 2]]) {
      const lines = state(name).getByRole("status");
      assert.deepEqual(await lines.allInnerTexts(), Array(count).fill("Loading"), `${label}: ${name} stays legible with ${reducedMotion}`);
      if (reducedMotion === "reduce") assert.equal(await lines.evaluateAll((nodes) => nodes.flatMap((node) => node.getAnimations({ subtree: true })).length), 0);
    }
  }
  await page.emulateMedia({ reducedMotion: "no-preference" });
  assert.equal(await state("Settings: one failed section").getByRole("alert").count(), 1, `${label}: the failed section says so once`);
  await assertNamed(state("Settings: one failed section"), "button", ["Retry"], label);
  await assertShown(state("Settings: not served yet"), ["Accounts are not reported yet", "Agents are not reported yet"], label);
  await assertNamed(state("Settings: storage"), "img", ["Disk use: Worktrees 8.1 GB, Build caches 6.4 GB, Package stores 3.9 GB, Agents 1.2 GB, Logs 310 MB, History 2.2 GB"], label);
  await assertShown(state("Settings: storage"), ["11 GB can be rebuilt"], label);
  await assertShown(state("Settings: backup"), ["Backed up 14 MB in /media/disk/goblins-backup", "it holds commits that have not landed in its project"], label);
  await assertNamed(state("Settings: backup"), "button", ["Back up", "Copy command"], label);
  await assertShown(state("Settings: backing up"), ["Backing up"], label);
  await assertShown(state("Settings: archived chat"), ["Pip", "Fix the lint warnings in the billing page and keep the tests passing", "done, Nov 4, 2026, 12:00 PM", "the agent stopped answering"], label);
  await assertNamed(state("Settings: archived chat"), "button", ["Delete archive through November 2026"], label);

  await assertShown(state("Settings: nothing pending"), ["Goblins 2.0.0", "up to date, checked 2 hours ago"], label);
  assert.equal(await state("Settings: nothing pending").locator("[data-keycap]").count(), 0, `${label}: no keycap with nothing pending`);
  assert.equal(await state("Settings: one update").locator("[data-keycap]").count(), 1, `${label}: the one update carries the keycap`);
  await assertNamed(state("Settings: one update"), "button", ["Update Goblins"], label);
  await assertNamed(state("Settings: several updates"), "button", ["Update Goblins", "Update Codex", "Update GitHub", "Update all"], label);
  assert.deepEqual(
    await state("Settings: several updates").locator("span.font-semibold").allTextContents(),
    ["Goblins 2.0.0", "Codex 0.147.0", "GitHub 1.3.2"],
    `${label}: the app first, then agents, then the rest`,
  );
  await assertShown(state("Settings: updates in flight"), ["installing 0.148.0", "0.1.24 waits for a quiet moment", "132.0 rolled back, its check opened no page in 30 seconds"], label);
  await assertNamed(state("Settings: updates in flight"), "img", ["installing", "waiting", "rolled back"], label);
  await assertNamed(state("Settings: updates in flight"), "button", ["Retry Chromium"], label);
  const notices = scene("Update notice").getByRole("status");
  assert.deepEqual(await notices.locator("span.font-semibold").allTextContents(), ["Goblins 2.0.1", "Goblins 2.0.1", "3 updates ready"], `${label}: update notices`);
  await assertShown(scene("Update notice"), ["faster tile resize", "Goblins, Codex, and GitHub"], label);
  await assertNamed(scene("Update notice"), "button", ["Update", "Open"], label);
  assert.deepEqual(
    await notices.getByRole("button", { name: "Update", exact: true }).evaluateAll((buttons) => buttons.map((button) => button.disabled)),
    [false, true],
    `${label}: an update being applied cannot be applied again`,
  );

  assert.equal(await state("Settings: one account").getByText("dana@atlas.example").count(), 1, `${label}: one account`);
  await assertNamed(state("Settings: several accounts"), "button", ["Sign in dana@atlas.example"], label);
  await assertNamed(state("Settings: plan at its limit"), "img", ["limit reached"], label);
  await assertShown(state("Settings: models"), ["Opus 5.5", "1M context, $5 in, $25 out", "200K context, $1 in, $5 out", "Sonnet 5.5", "Default, Plan, Accept edits", "High", "Per million tokens, models.dev, Dec 11"], label);
  await assertNamed(state("Settings: update available"), "button", ["Update Codex", "Sign in Gemini CLI"], label);
  assert.deepEqual(
    await state("Settings: a press in flight").getByRole("button", { name: /^(Update|Sign in|Install) / }).evaluateAll((buttons) => buttons.map((button) => button.disabled)),
    [true, true, true, true],
    `${label}: while a press is with the engine no other press is offered`,
  );
  await assertShown(state("Settings: more agents"), ["OpenCode", "1.0.3", "0.4.1, install failed"], label);
  await assertNamed(state("Settings: more agents"), "button", ["Install OpenCode"], label);
  await assertNamed(state("Settings: more agents"), "textbox", ["Search agents"], label);
  assert.equal(await state("Settings: more agents").getByText(/Goose|no build/).count(), 0, `${label}: an agent that cannot be installed here is left out with no reason shown`);
  await assertShown(state("Settings: agent states"), ["0.4.1, installed", "1.2.0, per use, failed, no reply to its probe"], label);
  await assertNamed(state("Settings: agent states"), "img", ["ready", "failed"], label);
  assert.equal(await state("Settings: key missing").getByLabel("ElevenLabs key").getAttribute("type"), "password", `${label}: a key is typed into a password field`);

  await assertNamed(state("Settings: no variables"), "heading", ["Variables live here"], label);
  await assertNamed(state("Settings: no variables"), "button", ["Scope: All projects", "Scope: atlas", "Add variable"], label);
  await assertShown(state("Settings: plain and secret"), ["changed Dec 5, Claude Code and Codex only", "from all projects, every agent", "from all projects, changed Dec 2, every agent"], label);
  assert.deepEqual(
    await state("Settings: plain and secret").locator("span.font-semibold").allTextContents(),
    ["DATABASE_URL=********", "LOG_LEVEL=debug", "NODE_ENV=development", "REGISTRY_TOKEN=********", "Add a variable"],
    `${label}: a secret shows a fixed mask and a plain variable its value`,
  );
  assert.equal(await state("Settings: plain and secret").getByRole("button", { name: /^Remove / }).count(), 2, `${label}: only a project's own variables can be removed from it`);
  await assertShown(state("Settings: quest waiting"), ["PAYMENTS_TOKEN", "Checkout review is waiting"], label);
  await assertNamed(state("Settings: quest waiting"), "button", ["Add PAYMENTS_TOKEN"], label);
  await assertShown(state("Settings: save failed"), ["Not saved: the keychain is locked"], label);
  assert.equal(await state("Settings: save failed").getByLabel("Value").getAttribute("type"), "password", `${label}: a secret is changed in a password field`);

  await assertNamed(state("Usage: empty"), "heading", ["Usage shows here"], label);
  await assertNamed(state("Usage: empty"), "button", ["New quest"], label);
  assert.equal(await state("Usage: error").getByRole("alert").count(), 2, `${label}: usage error`);
  await assertShown(state("Usage: not served yet"), ["Usage is not reported yet", "Context is not reported yet"], label);
  await assertShown(state("Usage: no documented source"), ["dana: no documented source", "voices-main: no documented source", "GitHub Actions usage could not be read: gh is not signed in"], label);
  assert.equal(await state("Usage: no documented source").getByText(/\$/).count(), 0, `${label}: no money figure without a source`);
  await assertShown(state("Usage: context open"), ["912K of 1M", "compacts at"], label);
  await assertNamed(state("Goblin tile: context gauge"), "button", ["Context 91% full"], label);
  const reported = state("Goblin tile: context as the agent reports it");
  await assertNamed(reported, "button", ["Context 42% full"], label);
  await assertShown(reported, ["84K of 200K", "The agent does not report what fills its context", "The agent reports no share at which it compacts"], label);
  assert.ok(await reported.getByText(/^Last compacted /).first().isVisible(), `${label}: the last compaction is not shown`);
  await assertNamed(reported, "img", ["What fills the context of Audit logs: Used 84K, Free 116K"], label);
}

async function assertSignInContent(page, label) {
  const state = (name) => page.getByRole("group", { name: `Sign-in: ${name}`, exact: true });
  const notUnderstood = "The controller returned a response this screen does not understand.";
  await assertShown(state("under way in a terminal"), ["found, signing in", "Finish in the terminal"], label);
  await assertNamed(state("under way in a terminal"), "button", ["Open terminal"], label);
  assert.equal(await state("under way in a terminal").getByRole("button", { name: /^Sign in/ }).count(), 0, `${label}: no second login is offered while one is open`);
  assert.equal(await state("under way in a terminal").getByRole("link").count(), 0, `${label}: no link before the login program hands one out`);
  await assertShown(state("a link to open"), ["login.example.test"], label);
  await assertNamed(state("a link to open"), "link", ["Open login.example.test"], label);
  await assertNamed(state("a link to open"), "button", ["Copy address"], label);
  assert.equal(await state("a link to open").getByText(/WXYZ|https:/).count(), 0, `${label}: a link is shown by its host, never as the address`);
  await assertShown(state("the link not read"), [notUnderstood, "Finish in the terminal"], label);
  await assertShown(state("choose a way"), ["Device code", "a login page and a code", "API key"], label);
  await assertNamed(state("choose a way"), "button", ["Sign in Codex with Device code", "Sign in Codex with API key"], label);
  assert.equal(await state("choose a way").getByRole("button", { name: "Sign in Codex", exact: true }).count(), 0, `${label}: the methods carry the next press`);
  assert.deepEqual(
    await state("a choice in flight").getByRole("button", { name: /^Sign in Codex with / }).evaluateAll((buttons) => buttons.map((button) => button.disabled)),
    [true, true],
    `${label}: no method is pressed while a press is with the engine`,
  );
  await assertShown(state("refused with the agent's words"), ["the code expired"], label);
  await assertNamed(state("refused with the agent's words"), "button", ["Sign in Codex"], label);
  await assertShown(state("refused without words"), ["Not signed in"], label);
  assert.equal(await state("a retry in flight").getByRole("button", { name: "Sign in Codex", exact: true }).isDisabled(), true, `${label}: no retry while a press is with the engine`);
  assert.equal(await state("signed in").getByText("found on this computer", { exact: true }).count(), 2, `${label}: a signed-in agent is shown ready`);
  await assertShown(state("a reply not understood"), [notUnderstood], label);
  await assertNamed(state("a reply not understood"), "button", ["Sign in Codex"], label);
  await assertShown(state("Settings, a link to open"), ["0.9.1, signing in", "login.example.test"], label);
  await assertNamed(state("Settings, a link to open"), "link", ["Open login.example.test"], label);
}

/** What the rows do when pressed, and that a typed secret stays in its field. */
async function assertSettingsBehavior(page, consoleLines) {
  const section = page.locator(SETTINGS_SECTION);
  const state = (name) => section.getByRole("group", { name, exact: true });

  const one = state("Settings: one account");
  await one.getByRole("button", { name: /dana@atlas\.example/ }).click();
  await one.getByText("Per million tokens, models.dev, Dec 11").waitFor();
  await one.getByRole("radiogroup", { name: "Models", exact: true }).getByRole("radio", { name: /^Opus 5\.5/ }).click();
  assert.equal(await one.getByRole("group", { name: "Model", exact: true }).getByText("Opus 5.5", { exact: true }).count(), 1, "a picked model becomes the default");
  await one.getByRole("button", { name: /dana@atlas\.example/ }).click();
  assert.equal(await one.getByText("Opus 5.5").count(), 0, "an open account closes on a second press");

  const agents = state("Settings: update available");
  assert.equal(await agents.getByRole("button", { name: "Install Lantern" }).count(), 0, "More agents stays closed until asked for");
  await agents.getByRole("button", { name: "More agents", exact: true }).click();
  await agents.getByRole("button", { name: "Install Lantern" }).waitFor();

  const pending = state("Settings: several updates");
  const autoUpdate = pending.getByRole("checkbox", { name: /Auto update/ });
  assert.equal(await autoUpdate.getAttribute("aria-checked"), "false");
  await autoUpdate.click();
  assert.equal(await autoUpdate.getAttribute("aria-checked"), "true");

  const variables = state("Settings: plain and secret");
  await variables.getByRole("button", { name: "Scope: All projects" }).click();
  await variables.getByText("LOG_LEVEL=info").waitFor();
  assert.equal(await variables.getByText("from all projects").count(), 0, "nothing is inherited in the scope for all projects");
  await variables.getByRole("button", { name: "Remove LOG_LEVEL" }).click();
  await variables.getByRole("button", { name: "Remove LOG_LEVEL" }).filter({ hasText: "Remove" }).waitFor();
  await variables.getByRole("button", { name: "Scope: atlas" }).click();
  await variables.getByText("LOG_LEVEL=debug").waitFor();

  const storage = state("Settings: storage");
  await storage.getByRole("button", { name: "Raise limit" }).click();
  await storage.getByText("50 GB", { exact: true }).waitFor();
  await storage.getByRole("button", { name: "Reset Storage limit", exact: true }).click();
  await storage.getByText("20 GB", { exact: true }).waitFor();

  const empty = state("Settings: no variables");
  await empty.getByRole("button", { name: "Add variable" }).click();
  const value = empty.getByLabel("Value");
  assert.equal(await value.getAttribute("type"), "text");
  await empty.getByLabel("Name").fill("API_KEY");
  assert.equal(await value.getAttribute("type"), "password", "a sensitive name is typed as a secret");
  assert.equal(await empty.getByRole("checkbox", { name: /Secret/ }).count(), 0, "a sensitive name cannot be saved as plain");
  await empty.getByText("Saved as a secret").waitFor();
  await empty.getByLabel("Name").fill("DATABASE_URL");
  assert.equal(await value.getAttribute("type"), "text");
  await value.fill(`postgres://user:${TYPED_SECRET}@db.example/app`);
  assert.equal(await value.getAttribute("type"), "password", "an address with credentials is typed as a secret");
  await empty.getByLabel("Name").fill("2FAST");
  await empty.getByRole("button", { name: "Save" }).click();
  await empty.getByText("Use letters, digits and underscores").waitFor();

  const failed = state("Settings: save failed");
  await failed.getByLabel("Value").fill(TYPED_SECRET);
  await failed.getByRole("button", { name: "Save" }).click();
  await failed.getByText("Not saved: the keychain is locked").waitFor();
  assert.equal(await failed.getByLabel("Value").inputValue(), TYPED_SECRET, "a failed save keeps what was typed for another try");

  const keys = state("Settings: key missing");
  const field = keys.getByLabel("ElevenLabs key");
  await field.fill(TYPED_SECRET);
  const leaks = await page.evaluate((secret) => {
    const found = [];
    if (document.body.innerText.includes(secret)) found.push("visible text");
    if (document.documentElement.outerHTML.includes(secret)) found.push("markup");
    return found;
  }, TYPED_SECRET);
  assert.deepEqual(leaks, [], "a typed secret is echoed nowhere outside its field");
  await field.press("Enter");
  await field.waitFor({ state: "detached" });
  assert.equal(await page.evaluate((secret) => document.documentElement.outerHTML.includes(secret), TYPED_SECRET), false, "a saved secret leaves nothing behind");
  assert.deepEqual(consoleLines.filter((line) => line.includes(TYPED_SECRET)), [], "a typed secret is never logged");

  await keys.getByRole("button", { name: "Remove OpenRouter key" }).click();
  await keys.getByRole("button", { name: "Remove OpenRouter key" }).filter({ hasText: "Remove" }).waitFor();
}

async function assertToolsContent(page, label) {
  const terminal = page.locator(TERMINAL_SECTION);
  await assertShown(terminal.getByRole("group", { name: "Terminal: terminals", exact: true }), ["atlas 2", "starting", "Start in", "shop-api"], label);
  await assertNamed(terminal.getByRole("group", { name: "Terminal: no projects", exact: true }), "heading", ["Terminals open here"], label);
  await assertNamed(terminal.getByRole("group", { name: "Terminal: no projects", exact: true }), "button", ["Add project"], label);
  assert.deepEqual(await terminal.getByRole("group", { name: "Terminal: starting", exact: true }).getByRole("button", { disabled: true }).allTextContents(), ["Open terminal"], `${label}: nothing starts twice`);
  const browserStates = page.locator(BROWSER_SECTION);
  const browserState = (name) => browserStates.getByRole("group", { name: `Browser: ${name}`, exact: true });
  await assertShown(browserState("choose a project"), ["Projects", "Atlas"], label);
  await assertShown(browserState("running sites"), ["Sites", "Maple Lane Bakery", "Captured 10:40 AM", "Not answering since 10:44 AM", "Studio docs", "Projects"], label);
  assert.equal(await browserState("running sites").locator("[data-picture] img").count(), 3, `${label}: a site's picture stays inside its card, and a site with none shows none`);
  assert.equal(await browserState("running sites").locator("b").count(), 0, `${label}: a name's markup is drawn as text`);
  const siteFrames = await browserState("running sites").locator("[data-picture]").evaluateAll((frames) => frames.map((frame) => Math.round(frame.getBoundingClientRect().width)));
  assert.equal(new Set(siteFrames).size, 1, `${label}: every site's frame has one size, with a picture or without`);
  await assertShown(browserState("watching a goblin"), ["Pip is driving", "Click", "Pip"], label);
  await assertNamed(browserState("watching a goblin"), "button", ["2 tabs", "Back", "Forward", "Reload", "Open in my tab", "Take control"], label);
  await assertNamed(browserState("watching a goblin"), "textbox", ["Address"], label);
  await assertNamed(browserState("watching a goblin"), "img", ["Page http://localhost:3000/login in Pip's tab, Pip is driving, Click"], label);
  assert.equal(await browserState("watching a goblin").getByRole("textbox", { name: "Address", exact: true }).isEditable(), false, `${label}: a goblin's address is read only`);
  await assertShown(browserState("goblin idle"), ["Nobody is acting", "Pip"], label);
  assert.equal(await browserState("taking control").getByRole("button", { name: "Taking control", exact: true }).isDisabled(), true, `${label}: control is asked for once`);
  await assertShown(browserState("in control"), ["You are in control", "Goblin calls are refused"], label);
  await assertNamed(browserState("in control"), "button", ["Release"], label);
  assert.equal(await browserState("in control").getByRole("textbox", { name: "Address", exact: true }).isEditable(), true, `${label}: the address takes typing in control`);
  await assertShown(browserState("calls refused"), ["2 calls from Pip refused"], label);
  assert.equal(await browserState("your tab").getByRole("button", { name: /control/i }).count(), 0, `${label}: the owner's own tab has nothing to take`);
  assert.equal(await browserState("your tab").getByRole("textbox", { name: "Address", exact: true }).isEditable(), true, `${label}: the owner's own tab takes typing`);
  await assertShown(browserState("unlisted address"), ["Not a site of this project"], label);
  await assertShown(browserState("engine refused"), ["Files do not open here"], label);
  await assertShown(browserState("tab list"), ["Tabs", "Sign in", "Pip", "Moss", "You", "New tab"], label);
  await assertNamed(browserState("tab list"), "button", ["Close Maple Lane Bakery", "Close Vite app"], label);
  await assertNamed(browserState("no tabs"), "heading", ["Pages show here"], label);
  await assertNamed(browserState("no tabs"), "button", ["New tab"], label);
  await assertShown(browserState("phone width"), ["Control needs a wider screen"], label);
  assert.equal(await browserState("phone width").getByRole("button", { name: /control/i }).count(), 0, `${label}: control is not offered at phone width`);
  await assertNamed(browserState("phone width"), "button", ["Back and forward", "Reload"], label);
  await assertNamed(browserState("phone menu"), "button", ["Back", "Forward"], label);
  await assertShown(browserState("not served"), ["The browser is not reported yet"], label);
  await assertShown(browserState("no browser"), ["No browser running"], label);
  await assertShown(browserState("closed"), ["Browser closed: the session ended"], label);
  await assertShown(browserState("disconnected"), ["Disconnected"], label);
  await assertShown(browserState("unexpected message"), ["Unexpected browser message"], label);
  await assertNamed(browserState("unexpected message"), "button", ["Reconnect"], label);
  const connections = page.locator(CONNECTIONS_SECTION);
  const open = connections.getByRole("group", { name: "Connections: row open", exact: true });
  await assertShown(open, ["Needs you to sign in", "Runs on a remote server", "Asks you before each call", "List pull requests", "Tool calls", "Atlas, just now", "denied", "outcome unknown", "3 tools, 1 waiting", "Signing in is not available yet"], label);
  await assertNamed(open, "img", ["waiting", "working", "done"], label);
  assert.equal(await open.getByText(/^[a-z]+_[a-z_]+$/).count(), 0, `${label}: no tool is shown as its identifier`);
  await assertShown(connections.getByRole("group", { name: "Connections: nothing yet", exact: true }), ["No tools allowed", "No calls yet"], label);
  await assertNamed(connections.getByRole("group", { name: "Connections: no connectors", exact: true }), "heading", ["Connections live here"], label);
  await assertNamed(connections.getByRole("group", { name: "Connections: no connectors", exact: true }), "button", ["Classic workspace"], label);
  const files = page.locator(FILES_SECTION);
  const filesState = (name) => files.getByRole("group", { name: `Files: ${name}`, exact: true });
  await assertShown(filesState("choose a project"), ["Projects", "Atlas", "Quests", "Login timeout fix"], label);
  await assertNamed(filesState("no projects"), "heading", ["Projects appear here"], label);
  await assertNamed(filesState("no projects"), "button", ["Add project"], label);
  await assertShown(filesState("all files"), ["All files", "3 files", "README.md"], label);
  await assertShown(filesState("in a folder"), ["src/auth", "src", "session.rs", "Some files are not listed"], label);
  await assertShown(filesState("search"), ["Matches", "session.rs", "src/auth", "11 more"], label);
  await assertShown(filesState("nothing matches"), ["Nothing matches"], label);
  await assertShown(filesState("not served"), ["Files are not reported yet"], label);
  await assertShown(filesState("text"), ["4 lines"], label);
  await assertShown(filesState("picture"), ["192 by 192"], label);
  await assertShown(filesState("too large"), ["Too large to show"], label);
  await assertShown(filesState("other kind"), ["PDF document", "Not shown here"], label);
  await assertShown(filesState("empty file"), ["Empty file"], label);
  await assertNamed(filesState("file failed"), "button", ["Retry"], label);
  const git = page.locator(GIT_SECTION);
  const gitState = (name) => git.getByRole("group", { name: `Git: ${name}`, exact: true });
  await assertShown(gitState("commit"), ["Changes", "session.rs", "History", "Read the token expiry once", "4f2a91c"], label);
  await assertNamed(gitState("commit"), "textbox", ["New branch", "Message"], label);
  await assertNamed(gitState("commit"), "button", ["session.rs, modified, 2 added, 1 removed", "refresh.rs, new file", "legacy.rs, deleted, 0 added, 2 removed"], label);
  await assertShown(gitState("ship"), ["No changes", "fix/login-timeout"], label);
  await assertNamed(gitState("ship"), "textbox", ["Title"], label);
  await assertShown(gitState("merge"), ["Pull request opened", "Open"], label);
  await assertShown(gitState("outcome unknown"), ["Merge outcome unknown"], label);
  await assertShown(gitState("delivery refused"), ["Changed since it was checked"], label);
  await assertShown(gitState("history not served"), ["History is not reported yet"], label);
  await assertShown(gitState("not a repository"), ["Not a Git repository", "No commits yet"], label);
  await assertShown(gitState("diff"), ["src/auth/session.rs", "Editing and notes are not reported yet", "6 unchanged lines"], label);
  await assertShown(gitState("notes and editing"), ["Sixty seconds early is enough for the slow phones"], label);
  await assertNamed(gitState("notes and editing"), "button", ["Edit", "Add a note on line 9", "Send note"], label);
  await assertNamed(gitState("editing"), "textbox", ["Edit src/auth/session.rs"], label);
  await assertShown(gitState("binary"), ["Binary file"], label);
  await assertShown(gitState("commit"), ["Commit"], label);
  assert.equal(await gitState("commit").getByRole("button", { name: "Commit", exact: true }).isDisabled(), true, `${label}: nothing commits before a message is written`);
}

async function assertOverlapContent(page, label) {
  const quests = page.locator(QUESTS_SECTION);
  const state = (name) => quests.getByRole("group", { name: `Quests: ${name}`, exact: true });
  await assertShown(state("new session"), ["CEO's choice", "Started as a new session", "Overlaps", "Decided by the CEO", "Decided by you", "Changes", "Lines 10-14, before 31", "Reported, unconfirmed"], label);
  await assertNamed(state("new session"), "button", ["Login timeout fix continues", "Remember me continues", "Remember me continues instead"], label);
  await assertNamed(state("new session"), "textbox", ["Reason for src/auth/session.rs", "Reason for src/auth/refresh.rs"], label);
  assert.equal(await state("new session").getByRole("button", { name: "Login timeout fix continues", exact: true }).isDisabled(), true, `${label}: nothing is decided without a reason`);
  assert.equal(await state("new session").getByRole("group", { name: "Overlap in src/auth/tokens.rs", exact: true }).getByRole("button", { name: /continues/ }).count(), 0, `${label}: an overlap the owner decided offers nothing`);
  await assertShown(state("queued and waiting"), ["Queued behind", "Waits for", "No stages yet"], label);
  await assertNamed(state("queued and waiting"), "button", ["Login timeout fix"], label);
  await assertShown(state("joined"), ["Added to the session of", "login-fix-2"], label);
  await assertShown(state("held"), ["Some changes are not listed", "more files changed than the engine records", "512 more files"], label);
  assert.equal(await state("deciding").getByRole("button", { name: "Remember me continues", exact: true }).isDisabled(), true, `${label}: a decision on its way cannot be sent twice`);
  await assertShown(state("decision refused"), ["deciding this would leave three quests each waiting on the next"], label);
  await assertShown(state("changes unreadable"), ["The controller returned changes this screen does not understand."], label);
  assert.equal(await state("older engine").getByText("Changes", { exact: true }).count(), 0, `${label}: an older engine leaves the card as it is`);
}

async function assertTrainContent(page, label) {
  const section = page.locator(MERGE_TRAIN_SECTION);
  const state = (name) => section.getByRole("group", { name: `Command Center: ${name}`, exact: true });
  const card = (name) => section.getByRole("group", { name, exact: true });
  await assertShown(state("engine reply"), ["Merge train", "Atlas", "Waiting for you, position 5", "Uncertain, position 6", "Queued, position 7", "Failed, position 4", "Landed, position 3"], label);
  await assertNamed(state("engine reply"), "button", ["Sign-in session expiry", "Search ranking", "Docs update", "Export speed", "Login timeout fix", "Remove Sign-in session expiry", "Remove Search ranking", "Remove Docs update"], label);
  assert.equal(await state("engine reply").getByRole("button", { name: /^Remove (?:Export speed|Login timeout fix)$/ }).count(), 0, `${label}: a failed or landed entry offers no removal`);
  const held = (name) => state(name).locator('[data-feature="merge-train-held"]');
  assert.equal(await held("engine reply").textContent(), "Train held since Dec 9, 2025, 11:33 AM: the default branch is broken until the release fix lands", `${label}: a held train says since when and the engine's reason`);
  assert.equal(await held("engine reply").locator("bdi").textContent(), "the default branch is broken until the release fix lands", `${label}: the engine's reason sits in its own bdi`);
  assert.ok(await held("engine reply").evaluate((line) => line.previousElementSibling?.tagName === "H3"), `${label}: the hold heads its project's group`);
  assert.equal(await held("held, no entries").textContent(), "Train held since Dec 9, 2026, 9:00 AM: the release is frozen until the demo ends", `${label}: a held train with no entries still shows its group`);
  await assertShown(state("held, no entries"), ["Studio"], label);
  assert.equal(await held("every state").count(), 0, `${label}: a train that is not held says nothing of a hold`);
  await assertShown(
    state("every state"),
    [
      "Committing, deadline 12:45 PM, position 3",
      "Verifying, deadline 11:00 PM, position 1",
      "Updating, deadline 12:40 PM, position 1",
      "Pushing, deadline 12:30 PM, position 1",
      "Merging, deadline 12:50 PM, position 1",
      "In merge queue, deadline 8:00 AM, position 1",
      "Queued, position 4",
      "Removed, position 1",
      "Removed, may have merged, position 2",
      "2 more on the train",
      "Retrying: the host did not answer",
    ],
    label,
  );
  await assertNamed(state("every state"), "button", ["Remove Font loading", "Remove Reduced motion", "Remove Card spacing"], label);
  assert.equal(await state("every state").getByRole("button", { name: /^Remove (?:Palette contrast|Token rename|Icon sprite|Theme switch|Readme refresh|Avatar upload)$/ }).count(), 0, `${label}: a step that may be acting, or an ended entry, offers no removal`);
  assert.equal(await state("every state").getByRole("group", { name: "Token rename", exact: true }).getByRole("img", { name: "working", exact: true }).count(), 1, `${label}: an updating entry wears the working mark`);
  const prominent = state("every state").locator('[data-feature="merge-train-possible-merge"]');
  assert.equal(await prominent.count(), 1, `${label}: only the removal that may have merged is set apart`);
  assert.ok((await prominent.textContent()).includes("may have happened; inspect the pull request"), `${label}: in the engine's sentence`);
  assert.ok(await state("removing").getByRole("status").filter({ hasText: "Removing" }).isVisible(), `${label}: a removal on its way says so`);
  assert.equal(await state("removing").getByRole("button", { name: "Remove Docs update", exact: true }).count(), 0, `${label}: and cannot be sent twice`);
  assert.ok((await state("removal refused").getByRole("alert").textContent()).includes("the owner turns Away off first"), `${label}: a refusal is shown in the engine's words`);
  await assertShown(state("unreadable"), ["The controller returned a merge train this screen does not understand."], label);
  await assertNamed(state("unreadable"), "button", ["Retry"], label);
  assert.ok((await state("out of date").getByRole("alert").textContent()).startsWith("Possibly out of date: The controller returned"), `${label}: a train whose read failed keeps its rows and says it may be out of date`);
  await assertShown(state("out of date"), ["Waiting for you, position 5", "Landed, position 3"], label);
  assert.equal(await state("out of date").getByRole("button", { name: /^Remove/ }).count(), 0, `${label}: and offers no removal until a fresh read`);
  for (const name of ["Waits for your approval: Sign-in session expiry", "Landing to inspect: Search ranking", "May have merged: Avatar upload", "Did not land: Export speed"]) {
    await assertNamed(card(name), "button", ["Open quest"], label);
  }
  await assertNamed(card("Waits for your approval: Sign-in session expiry"), "button", ["Remove Sign-in session expiry", "Next card"], label);
  assert.equal(await card("Did not land: Export speed").getByRole("button", { name: /^Remove/ }).count(), 0, `${label}: a failed landing offers no removal`);
  assert.equal(await card("May have merged: Avatar upload").locator('[data-feature="merge-train-possible-merge"]').count(), 1, `${label}: the card sets the possible merge apart`);
  assert.ok(await card("Landing card: removing").getByRole("status").filter({ hasText: "Removing" }).isVisible(), `${label}: a card removing says so`);
  assert.ok((await card("Landing card: refused").getByRole("alert").textContent()).includes("the owner turns Away off first"), `${label}: a card shows the refusal`);
  assert.ok((await card("Landing card: out of date").getByRole("alert").textContent()).startsWith("Possibly out of date: "), `${label}: a card from a train whose read failed says so`);
  assert.equal(await card("Landing card: out of date").getByRole("button", { name: /^Remove/ }).count(), 0, `${label}: and offers no removal`);
}

const SERVED_TODAY = {
  "/v2/playbooks": { playbooks: [{ id: "bug-fix", title: "Bug fix", when_to_use: "", default_tier: "standard", rules: [], stages: [{ id: "fix", title: "Fix the root cause", role: "implement", connectors: [] }] }] },
  "/v2/catalog": {
    schema_version: 1,
    revision: 1,
    document: { harnesses: [], auth_profiles: [], environments: [], browsers: [], mcp_servers: [{ id: "github", label: "GitHub", enabled: true, transport: { kind: "http", url: "https://mcp.example" }, allowed_tools: ["search_issues"] }] },
  },
  "/v2/portfolio/ceo": { ceo: { project_id: "atlas", chat_id: "ceo-1" } },
  "/v2/chats/ceo-1": { chat: { id: "ceo-1", kind: "claude_code", model: "Opus 5.5", cwd: "/code/atlas", turns: [] } },
  "/v2/projects": { projects: [{ id: "atlas", name: "atlas", cwd: "/code/atlas", created_at_ms: 1 }] },
};

async function assertLiveTiles(page) {
  const asked = [];
  await page.route("**/v2/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    asked.push({ path, token: request.headers()["x-goblins-token"] });
    const body = SERVED_TODAY[path];
    if (body && request.method() === "GET") await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(body) });
    else await route.fulfill({ status: request.method() === "GET" ? 404 : 405, body: "" });
  });
  const section = page.locator(SETTINGS_SECTION);
  const settings = section.getByRole("group", { name: "Settings: live", exact: true });
  await settings.getByRole("button", { name: "Ask the engine" }).click();
  const openSection = async (name) => {
    await openSettingsSection(settings, name);
    return settings.getByRole("group", { name, exact: true });
  };
  for (const [name, lines] of [
    ["Playbooks", ["Bug fix", "1 stage, standard checking"]],
    ["About", ["Updates are not reported yet"]],
    ["Agents", ["Accounts are not reported yet", "Agents are not reported yet"]],
    ["Keys", ["Keys are not reported yet"]],
    ["Variables", ["Variables are not reported yet"]],
    ["Storage", ["Storage is not reported yet"]],
    ["CEO", ["claude code", "Opus 5.5"]],
    ["Connectors", ["GitHub", "1 tool"]],
  ]) {
    const shown = await openSection(name);
    await shown.getByText(lines[0], { exact: true }).waitFor();
    await assertShown(shown, lines, "live");
    assert.equal(await shown.getByText(/[$%]|\d GB/).count(), 0, `live: ${name} shows no figure without a source`);
    assert.equal(await shown.getByRole("button", { name: /Install/ }).count(), 0, `live: ${name} offers no install while installed agents are unknown`);
  }

  const usage = section.getByRole("group", { name: "Usage: live", exact: true });
  await assertShown(usage, ["Usage is not reported yet", "Context is not reported yet"], "live");
  assert.equal(await usage.getByText(/[$%]/).count(), 0, "live: no usage figure without a source");

  const paths = asked.map((request) => request.path);
  for (const path of ["/v2/updates", "/v2/accounts", "/v2/agents", "/v2/keys", "/v2/environment", "/v2/storage", "/v2/usage", "/v2/usage/contexts", "/v2/playbooks", "/v2/catalog"]) {
    assert.ok(paths.includes(path), `live: ${path} was not asked`);
  }
  assert.ok(asked.every((request) => request.token === "gallery"), "live: every request carries the token");
  await assertClean(page, SETTINGS_SECTION, "live");
  await page.unroute("**/v2/**");
}

let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.GOBLINS_TEST_CHROMIUM });
  const errors = [];
  const consoleLines = [];
  const open = async (viewport) => {
    const page = await browser.newPage({ viewport, timezoneId: "UTC" });
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => {
      consoleLines.push(message.text());
      // A request the engine does not serve is logged by the browser itself, and is the state under test.
      if (message.type() === "error" && !message.location().url.includes("/v2/")) errors.push(message.text());
    });
    await page.goto(`http://127.0.0.1:${server.address().port}/#gallery`);
    await page.getByRole("heading", { name: "Gallery" }).waitFor();
    return page;
  };
  const chooseTheme = async (page, theme) => {
    await page.getByRole("button", { name: theme, exact: true }).click();
    await page.evaluate(() => document.fonts.ready);
    await page.waitForLoadState("networkidle");
  };

  const page = await open({ width: 1320, height: 1000 });
  for (const theme of ["Night", "Light"]) {
    await chooseTheme(page, theme);
    await assertClean(page, ".ui", theme);
    await assertSettingsContent(page, theme);
    await assertToolsContent(page, theme);
    await assertOverlapContent(page, theme);
    await assertTrainContent(page, theme);
    await assertSignInContent(page, theme);
  }
  await assertSettingsBehavior(page, consoleLines);
  await assertClean(page, SETTINGS_SECTION, "after pressing");
  await assertLiveTiles(page);
  await page.close();

  const phone = await open({ width: 390, height: 844 });
  for (const theme of ["Night", "Light"]) {
    await chooseTheme(phone, theme);
    const label = `${theme} at phone width`;
    const width = await phone.locator(SETTINGS_SECTION).evaluate((section) => section.getBoundingClientRect().width);
    assert.ok(width <= 390, `${label}: the settings scenes are ${width}px wide`);
    assert.deepEqual(await phone.evaluate(overflowing, SETTINGS_SECTION), [], `${label}: nothing reaches past the edge`);
    await assertClean(phone, SETTINGS_SECTION, label);
    assert.deepEqual(await phone.evaluate(overflowing, QUESTS_SECTION), [], `${label}: no quest state reaches past the edge`);
    await assertClean(phone, QUESTS_SECTION, label);
    for (const section of [TERMINAL_SECTION, BROWSER_SECTION, CONNECTIONS_SECTION, FILES_SECTION, GIT_SECTION]) {
      assert.deepEqual(await phone.evaluate(overflowing, section), [], `${label}: nothing in ${section} reaches past the edge`);
      await assertClean(phone, section, label);
    }
    await assertToolsContent(phone, label);
    await assertOverlapContent(phone, label);
    assert.deepEqual(await phone.evaluate(overflowing, MERGE_TRAIN_SECTION), [], `${label}: no merge train state reaches past the edge`);
    await assertClean(phone, MERGE_TRAIN_SECTION, label);
    await assertTrainContent(phone, label);
    await assertSettingsContent(phone, label);
    await assertSignInContent(phone, label);
  }
  await phone.close();

  assert.deepEqual(errors, []);
  console.log("Passed gallery button names, text sizes, border depth, clipped text and images in both themes");
  console.log("Passed settings, usage and help content, behavior, secrecy and live empty states in both themes at desktop and phone width");
  console.log("Passed terminal, browser, connections, files and Git states in both themes at desktop and phone width");
  console.log("Passed every sign-in outcome in the first run and Settings in both themes at desktop and phone width");
} finally {
  await browser?.close();
  server.close();
  server.closeAllConnections();
}
