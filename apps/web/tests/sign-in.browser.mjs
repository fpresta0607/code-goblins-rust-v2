import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { randomUUID } from "node:crypto";
import { chromium, expect } from "@playwright/test";
import { addSigningInAgents, SIGN_IN_LINK, SIGN_IN_REASON } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, openSettingsSection, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const HOST = new URL(SIGN_IN_LINK).host;
const NOT_UNDERSTOOD = "The controller returned a response this screen does not understand.";

const errors = [];
const passed = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });

async function openPage(fixture) {
  const context = await browser.newContext({ viewport: DESKTOP, serviceWorkers: "block" });
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  const page = await context.newPage();
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
    errors.push(message.text());
  });
  await fixture.install(page);
  return page;
}

function signingInFixture() {
  const fixture = createFixtureController();
  fixture.permissions = [];
  fixture.question.answer = { kind: "skip" };
  addSigningInAgents(fixture);
  return fixture;
}

const signIns = (fixture, agentId) => fixture.requests.filter((request) => request.path === `/v2/agents/${agentId}/sign-in`).map((request) => request.body);
const agentOf = (fixture, agentId) => fixture.agents.agents.find((agent) => agent.id === agentId);
const setTheme = (page, theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const hasNoLoadingLine = () => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim()));

async function reviewInBothThemes(page, name) {
  for (const theme of ["night", "light"]) {
    await setTheme(page, theme);
    await page.mouse.move(0, 0);
    await page.waitForFunction(hasNoLoadingLine);
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
    });
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme}: ${rule}`);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `${name}-${theme}-desktop.png`) });
    }
  }
  await setTheme(page, "night");
}

async function check(name, run) {
  try {
    await run();
  } catch (error) {
    error.message = `${name}: ${error.message}`;
    throw error;
  }
  passed.push(name);
}

try {
  const first = signingInFixture();
  const page = await openPage(first);
  const card = page.locator('[data-feature="first-run-agents"]');
  const terminal = page.getByRole("region", { name: "Terminal", exact: true });
  const button = (name) => card.getByRole("button", { name, exact: true });
  const engineAnswer = first.answerSignIn;
  await page.goto(origin);
  await card.getByText("First, your agents", { exact: true }).waitFor();

  for (const setup of ["remote", "wsl", "wsl-browser", "unavailable", "blocked", "device", "hosted"]) {
    await check("the sign-in step while the agent waits on " + setup, async () => {
      const fixture = signingInFixture();
      const owner = await openPage(fixture);
      const held = Promise.withResolvers();
      const attempt = randomUUID();
      const isDesktop = setup === "wsl" || setup === "unavailable";
      const calls = [];
      if (isDesktop) {
        await owner.exposeFunction("requestForward", (command, args) => {
          calls.push({ command, args });
          if (setup === "unavailable") throw new Error("Unavailable");
        });
        await owner.addInitScript(() => { window.__TAURI_INTERNALS__ = { invoke: window.requestForward }; });
      }
      const link = setup === "hosted" ? { url: "https://login.example.test/authorize?redirect_uri=https://console.example.test/done" } : setup === "device" ? { url: SIGN_IN_LINK } : {
        url: "https://login.example.test/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A48123%2Fdone&state=" + randomUUID(),
        forward: { port: 48123, host: "engine.example", loopback: "127.0.0.1", attempt, is_wsl: isDesktop || setup === "wsl-browser", is_localhost: true, is_blocked: setup === "blocked" },
      };
      await owner.route("**/v2/agents/pi/sign-in", async (route) => {
        fixture.signInLinks.set("pi", link);
        await held.promise;
        await route.fulfill({ json: { agent: { reason: null }, sign_in: { outcome: "not_signed_in" }, methods: [] } });
      });
      await owner.goto(origin);
      await owner.getByRole("button", { name: "Sign in Pi", exact: true }).click();
      const step = owner.getByRole("listitem", { name: "Forwarded connection" });
      try {
        const row = owner.locator('[data-feature="sign-in-link"]');
        if (setup === "wsl-browser") {
          await expect(step).toContainText("Use the Windows desktop app to forward port 48123");
          await expect(row).toHaveCount(0);
          await expect(step.locator("code")).toHaveCount(0);
          await expect(step.getByRole("button", { name: "Copy command" })).toHaveCount(0);
        } else if (setup === "unavailable" || setup === "blocked") {
          await expect(step).toContainText("Could not verify port 48123");
          await expect(row).toHaveCount(0);
          await expect(step.locator("code")).toHaveCount(0);
        } else {
          await expect(row).toBeVisible();
          await expect(row.getByRole("link")).toHaveCSS("transition-duration", "0s");
        }
        if (setup === "device" || setup === "hosted") {
          await expect(step).toHaveCount(0);
        } else if (setup === "wsl") {
          await expect(step).toContainText("Port 48123 forwarded to WSL");
          await expect(step.locator("code")).toHaveCount(0);
        } else if (setup === "remote") {
          const command = "ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:48123:127.0.0.1:48123 -L [::1]:48123:127.0.0.1:48123 engine.example";
          await expect(step).toContainText("Port 48123 needs a forwarded connection");
          await expect(step.locator("code")).toHaveText(command);
          await step.getByRole("button", { name: "Copy command" }).click();
          assert.equal(await owner.evaluate(() => navigator.clipboard.readText()), command);
          await owner.emulateMedia({ reducedMotion: "reduce" });
          for (const width of [1440, 720, 390]) {
            await owner.setViewportSize({ width, height: 900 });
            await step.getByRole("button", { name: "Copy command" }).focus();
            await reviewInBothThemes(owner, "sign-in-forward-" + width);
          }
        }
        assert.deepEqual(calls, isDesktop ? [{ command: "forward_sign_in", args: { attempt } }] : []);
      } finally {
        fixture.signInLinks.delete("pi");
        held.resolve();
      }
      await expect(owner.locator('[data-feature="sign-in-refused"]')).toBeVisible();
      await expect(step).toHaveCount(0);
      await owner.context().close();
    });
  }

  await check("test_sign_in_refuses_reply_without_outcome", async () => {
    let isGarbled = true;
    first.answerSignIn = (agent, body) => {
      if (agent.id !== "lantern" || !isGarbled) return engineAnswer(agent, body);
      isGarbled = false;
      return { sign_in: { method_id: null, session_id: null } };
    };
    await button("Sign in Lantern").click();
    await card.getByRole("alert").filter({ hasText: "Could not sign in Lantern" }).waitFor();
    await expect(card.getByText(NOT_UNDERSTOOD)).toHaveCount(0);
    await expect(terminal).toHaveCount(0);
    assert.equal(agentOf(first, "lantern").state, "needs_sign_in");
    await expect(card.getByText("found, not signed in")).toHaveCount(4);
    await button("Sign in Lantern").click();
    await expect(card.getByRole("alert")).toHaveCount(0);
    const [refused, retried] = signIns(first, "lantern");
    assert.deepEqual(retried, refused, "a retry after a reply that was not understood repeats the same operation, never a new one");
    first.answerSignIn = engineAnswer;
  });

  await check("a signed_in reply reloads the agents and shows the agent ready", async () => {
    await expect(card.getByRole("button", { name: /^Sign in Lantern/ })).toHaveCount(0);
    await expect(card.getByText("found on this computer")).toHaveCount(2);
    await reviewInBothThemes(page, "sign-in-signed-in");
  });

  await check("test_sign_in_choose_method_reposts_with_method_id", async () => {
    await button("Sign in Gemini CLI").click();
    const ways = card.getByRole("group", { name: "Ways to sign in Gemini CLI", exact: true });
    await ways.waitFor();
    await expect(ways.getByText("Device code", { exact: true })).toBeVisible();
    await expect(ways.getByText("a login page and a code", { exact: true })).toBeVisible();
    await expect(ways.getByText("API key", { exact: true })).toBeVisible();
    await expect(button("Sign in Gemini CLI")).toHaveCount(0);
    await reviewInBothThemes(page, "sign-in-choose-method");
    await ways.getByRole("button", { name: "Sign in Gemini CLI with API key", exact: true }).click();
    await expect(ways).toHaveCount(0);
    const [asked, chosen] = signIns(first, "gemini");
    assert.deepEqual(Object.keys(asked), ["operation_id"], "the first press names no method");
    assert.equal(chosen.method_id, "api-key");
    assert.notEqual(chosen.operation_id, asked.operation_id, "a chosen method is a new press with a new operation");
    await expect(card.getByText("found on this computer")).toHaveCount(3);
  });

  await check("test_sign_in_not_signed_in_says_so_without_the_engines_words", async () => {
    await button("Sign in Pi").click();
    const refused = card.locator('[data-feature="sign-in-refused"]');
    await expect(refused).toHaveText(/^Not signed in/);
    await expect(card.getByText(SIGN_IN_REASON)).toHaveCount(0);
    await expect(card.getByRole("button", { name: "Sign in Pi", exact: true })).toHaveCount(1);
    await reviewInBothThemes(page, "sign-in-not-signed-in");
    await refused.getByRole("button", { name: "Sign in Pi", exact: true }).click();
    await expect.poll(() => signIns(first, "pi").length).toBe(2);
    const [once, again] = signIns(first, "pi");
    assert.notEqual(again.operation_id, once.operation_id, "signing in again after a refusal is a new operation");
    assert.equal(again.method_id, undefined);
    await expect(refused).toHaveText(/^Not signed in/);
  });

  await check("test_sign_in_terminal_started_opens_terminal_tile", async () => {
    first.answerSignIn = (agent, body) => {
      const reply = engineAnswer(agent, body);
      first.signInLinks.delete(agent.id);
      return reply;
    };
    await button("Sign in Codex").click();
    await terminal.waitFor();
    await expect.poll(() => first.frames.some((frame) => frame.type === "attached" && frame.url.includes("/v2/sessions/agent-sign-in-codex/terminal/ws"))).toBe(true);
    const steps = card.getByRole("list", { name: "Codex sign-in", exact: true });
    await expect(steps.getByText("Finish in the terminal", { exact: true })).toBeVisible();
    await expect(card.getByText("found, signing in", { exact: true })).toBeVisible();
    await expect(card.getByRole("button", { name: /^Sign in Codex/ })).toHaveCount(0);
    await expect(steps.getByRole("link")).toHaveCount(0);
    await reviewInBothThemes(page, "sign-in-terminal-started");
    first.answerSignIn = engineAnswer;
  });

  await check("a pending sign-in shows its link by host beside Open, never the bare address, and opens it only on a press", async () => {
    const popups = [];
    page.on("popup", (popup) => popups.push(popup));
    first.signInLinks.set("codex", { url: SIGN_IN_LINK, at_ms: Date.now() });
    const link = card.getByRole("link", { name: `Open ${HOST}`, exact: true });
    await link.waitFor();
    await expect(card.locator('[data-feature="sign-in-link"]').getByText(HOST, { exact: true })).toBeVisible();
    assert.equal(await link.getAttribute("href"), SIGN_IN_LINK);
    assert.equal(await link.getAttribute("target"), "_blank");
    assert.deepEqual((await link.getAttribute("rel")).split(" ").sort(), ["noopener", "noreferrer"]);
    assert.equal(await page.evaluate((address) => document.body.innerText.includes(address), SIGN_IN_LINK), false, "the address itself is never shown");
    assert.equal(await page.evaluate(() => document.body.innerText.includes("WXYZ-1234")), false, "nor any part of its path");
    assert.equal(popups.length, 0, "nothing opens by itself");
    await expect(card.getByRole("listitem", { name: "Forwarded connection" })).toHaveCount(0);
    await reviewInBothThemes(page, "sign-in-link");

    await card.getByRole("button", { name: "Copy address", exact: true }).click();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), SIGN_IN_LINK);

    const referers = [];
    await page.context().route(`https://${HOST}/**`, (route) => {
      referers.push(route.request().headers().referer ?? null);
      return route.fulfill({ contentType: "text/html", body: "<title>Sign in</title>" });
    });
    const [opened] = await Promise.all([page.waitForEvent("popup"), link.click()]);
    await opened.waitForLoadState();
    assert.equal(opened.url(), SIGN_IN_LINK);
    assert.equal(await opened.evaluate(() => window.opener), null, "the login page cannot reach back into the app");
    assert.deepEqual(referers, [null], "the app's address is not sent to the login page");
    await opened.close();
  });

  await check("after a reload the same login terminal is offered again, and no second login is started", async () => {
    await page.reload();
    const steps = card.getByRole("list", { name: "Codex sign-in", exact: true });
    await steps.waitFor();
    await terminal.getByRole("button", { name: "Close tile", exact: true }).click();
    await expect(terminal).toHaveCount(0);
    const attachments = () => first.frames.filter((frame) => frame.type === "attached" && frame.url.includes("/v2/sessions/agent-sign-in-codex/terminal/ws")).length;
    const attachedBefore = attachments();
    await steps.getByRole("button", { name: "Open terminal", exact: true }).click();
    await terminal.waitFor();
    await expect.poll(attachments).toBe(attachedBefore + 1);
    assert.equal(signIns(first, "codex").length, 1, "the reload started nothing");
  });

  await check("the link is gone once the agent reports ready, and its reading stops", async () => {
    const linkReads = [];
    const shellReads = [];
    page.on("request", (request) => {
      const { pathname } = new URL(request.url());
      if (pathname === "/v2/agents/codex/sign-in-link") linkReads.push(pathname);
      if (pathname === "/v2/chats") shellReads.push(pathname);
    });
    await card.getByRole("link", { name: `Open ${HOST}`, exact: true }).waitFor();
    Object.assign(agentOf(first, "codex"), { state: "ready", sign_in: null });
    first.signInLinks.delete("codex");
    await expect(card.getByRole("list", { name: "Codex sign-in", exact: true })).toHaveCount(0);
    await expect(card.getByRole("link")).toHaveCount(0);
    await expect(card.getByText("found on this computer")).toHaveCount(4);
    const readsWhenReady = linkReads.length;
    const shellReadsWhenReady = shellReads.length;
    await expect.poll(() => shellReads.length, { timeout: 15_000 }).toBeGreaterThanOrEqual(shellReadsWhenReady + 2);
    assert.equal(linkReads.length, readsWhenReady, "the link is not read once the agent is ready");
  });
  await page.context().close();

  const settings = signingInFixture();
  const ceoTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
  settings.chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [ceoTurn], takeovers: [] });
  settings.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
  settings.isScriptingTurns = true;
  settings.turnEvents.set(ceoTurn.id, [{ seq: 1, turn_id: ceoTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);
  const settingsPage = await openPage(settings);
  await settingsPage.goto(origin);
  await settingsPage.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Settings", exact: true }).click();
  const tile = settingsPage.getByRole("region", { name: "Settings", exact: true });
  await openSettingsSection(tile, "Agents");
  const settingsTerminal = settingsPage.getByRole("region", { name: "Terminal", exact: true });

  await check("Settings signs an agent in the same way: its terminal opens beside Settings and the link shows its host", async () => {
    await tile.getByRole("button", { name: "Sign in Codex", exact: true }).click();
    await settingsTerminal.waitFor();
    await expect(tile.getByText("0.147.0, signing in", { exact: true })).toBeVisible();
    await tile.getByRole("link", { name: `Open ${HOST}`, exact: true }).waitFor();
    await reviewInBothThemes(settingsPage, "sign-in-settings-link");
  });

  await check("Settings offers the methods and a pick posts again with its method", async () => {
    await tile.getByRole("button", { name: "Sign in Gemini CLI", exact: true }).click();
    const ways = tile.getByRole("group", { name: "Ways to sign in Gemini CLI", exact: true });
    await ways.getByRole("button", { name: "Sign in Gemini CLI with API key", exact: true }).click();
    await expect(ways).toHaveCount(0);
    const [asked, chosen] = signIns(settings, "gemini");
    assert.equal(chosen.method_id, "api-key");
    assert.notEqual(chosen.operation_id, asked.operation_id);
  });

  await check("Settings shows the refusal and signs in again as a new operation", async () => {
    await tile.getByRole("button", { name: "Sign in Pi", exact: true }).click();
    const refused = tile.locator('[data-feature="sign-in-refused"]');
    await expect(refused).toHaveText(new RegExp(`^${SIGN_IN_REASON}`));
    await refused.getByRole("button", { name: "Sign in Pi", exact: true }).click();
    await expect.poll(() => signIns(settings, "pi").length).toBe(2);
    const [once, again] = signIns(settings, "pi");
    assert.notEqual(again.operation_id, once.operation_id);
  });

  await check("Settings drops the link once the agent reports ready", async () => {
    Object.assign(agentOf(settings, "codex"), { state: "ready", sign_in: null });
    settings.signInLinks.delete("codex");
    await expect(tile.getByRole("link")).toHaveCount(0);
    await expect(tile.getByText("0.147.0, ready", { exact: true })).toBeVisible();
  });
  await settingsPage.context().close();

  assert.deepEqual(errors, []);
  console.log(`Sign-in browser check passed against the fixture controller: ${passed.join("; ")}.`);
} finally {
  await browser.close();
}
