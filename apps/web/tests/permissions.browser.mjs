import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const FOLDER = "/projects/atlas";
const INPUT = JSON.stringify({ command: ["cargo", "test", "login", "--", "--nocapture"], env: { NOTE: "a  b\nc" } });
const SESSION_FILE = `${FOLDER}/src/auth/session.rs`;

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const fixture = fixtureFor("waiting-permission");
const pipChat = fixture.chats.find((chat) => chat.id === "pip-chat");
Object.assign(pipChat, { kind: "acp", sandbox: "project_write", permissions: { mode: "supervised", allowed_in_chat: ["remembered"] } });
const turnId = pipChat.turns[0].id;
const now = Date.now();
fixture.permissions = [
  {
    id: "11111111-aaaa-4111-8111-111111111111",
    chat_id: pipChat.id,
    turn_id: turnId,
    title: "Run the login tests",
    tool_kind: "execute",
    command: "cargo test login -- --nocapture",
    raw_input: INPUT,
    folder: FOLDER,
    options: [{ index: 0, kind: "allow_once", label: "Allow" }, { index: 1, kind: "reject_once", label: "Reject" }],
    created_at_ms: now - 3000,
  },
  {
    id: "22222222-aaaa-4222-8222-222222222222",
    chat_id: pipChat.id,
    turn_id: turnId,
    title: "Write the session refresh",
    tool_kind: "edit",
    folder: FOLDER,
    raw_input: JSON.stringify({ path: SESSION_FILE, replace_all: false }),
    paths: [SESSION_FILE, FOLDER + "/two  spaces\n.txt"],
    changes: [{ path: SESSION_FILE, old_text: "refresh_at: expiry,\n", new_text: "refresh_at: expiry - REFRESH_MARGIN,\n", is_cut: false },
      { path: "empty.txt", old_text: null, new_text: "", is_cut: false },
    ],
    options: [{ index: 0, kind: "allow_once", label: "Allow" }, { index: 1, kind: "reject_once", label: "Reject" }],
    created_at_ms: now - 2000,
  },
  {
    id: "33333333-aaaa-4333-8333-333333333333",
    chat_id: pipChat.id,
    turn_id: turnId,
    title: "Pull the notes",
    tool_kind: "execute",
    command: "git -C /home/owner/notes pull",
    folder: "/home/owner/notes",
    raw_input: JSON.stringify({ command: "git -C /home/owner/notes pull", cwd: "/home/owner/notes" }),
    is_outside_sandbox: true,
    options: [{ index: 0, kind: "allow_once", label: "Allow" }, { index: 1, kind: "reject_once", label: "Reject" }],
    created_at_ms: now - 1000,
  },
];

const edit = fixture.permissions[1];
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
const commandCenter = page.locator('[data-feature="command-center"]');
const card = commandCenter.locator('[data-feature="permission-card"]');
const pipTile = page.locator('[data-feature="goblin"]');
const pipField = pipTile.getByRole("textbox");
const picker = page.getByRole("button", { name: /^Permission mode: / });
const modes = page.getByRole("listbox", { name: "Permission mode", exact: true });
const decisions = () => fixture.requests.filter((request) => /\/permissions\/[^/]+$/.test(request.path)).map((request) => request.body);

const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const openCommandCenter = async () => {
  if ((await crew.count()) === 0) await page.getByRole("button", { name: /^Command Center/ }).first().click();
  else if ((await commandCenter.count()) === 0) await crew.getByRole("button", { name: /^Command Center/ }).click();
  await commandCenter.waitFor();
};
const openPip = async () => {
  if ((await picker.count()) > 0) return;
  if ((await crew.count()) === 0) await page.getByRole("button", { name: /^Login tests,/ }).click();
  else await crew.getByRole("button", { name: /^Login tests/ }).click();
  await picker.waitFor();
};
const review = async (name, show) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    const widths = name === "permission-command" || name === "permission-change" || name === "permission-long" || name === "permission-mode" ? ["desktop", "narrow", "phone"] : ["desktop", "phone"];
    for (const width of widths) {
      await page.emulateMedia({ reducedMotion: width === "narrow" ? "reduce" : "no-preference" });
      await page.setViewportSize(width === "narrow" ? { width: name === "permission-mode" ? 1280 : 1040, height: 900 } : VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      const shown = await show();
      await shown.waitFor();
      if (width === "narrow") {
        const action = name === "permission-mode" ? modes.getByRole("option").first() : card.getByRole("button", { name: "Decline", exact: true });
        await action.focus();
        await expect(action).toBeFocused();
      }
      await shown.scrollIntoViewIfNeeded();
      await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
      });
      const label = `${name} ${theme} ${width}`;
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
};

try {
  await page.goto(origin);
  await crew.getByRole("button", { name: "Command Center, 3 waiting", exact: true }).waitFor();

  await openCommandCenter();
  await expect(card).toContainText("cargo test login -- --nocapture");
  assert.deepEqual(await card.locator('bdi[dir="ltr"]').allTextContents(), ["cargo test login -- --nocapture", JSON.stringify(FOLDER), INPUT]);
  await expect(card).toContainText(FOLDER);
  await expect(card.getByRole("button", { name: "Allow in this chat", exact: true })).toBeVisible();
  await expect(card.getByRole("button", { name: "Decline", exact: true })).toBeVisible();
  await review("permission-command", async () => {
    await openCommandCenter();
    return card.getByText("cargo test login -- --nocapture", { exact: true });
  });
  await card.getByRole("button", { name: "Allow in this chat", exact: true }).click();
  await expect.poll(decisions).toEqual([{ option_index: 0, scope: "chat" }]);

  await expect(card.getByRole("figure", { name: `Changes to ${SESSION_FILE}` })).toBeVisible();
  await expect(card).toContainText("refresh_at: expiry - REFRESH_MARGIN,");
  assert.ok((await card.locator('bdi[dir="ltr"]').allTextContents()).includes(JSON.stringify(FOLDER + "/two  spaces\n.txt")));
  assert.ok((await card.getByRole("figure", { name: `Changes to ${SESSION_FILE}` }).locator("pre").textContent()).includes("REFRESH_MARGIN,\\n"));
  const emptyWrite = card.getByRole("figure", { name: "Changes to empty.txt" });
  await expect(emptyWrite).toContainText("Write empty file");
  await review("permission-change", async () => {
    await openCommandCenter();
    return card.getByRole("figure", { name: `Changes to ${SESSION_FILE}` });
  });
  await card.getByRole("button", { name: "Decline", exact: true }).click();
  await expect.poll(decisions).toEqual([{ option_index: 0, scope: "chat" }, { option_index: 1 }]);

  await expect(card).toContainText("Outside the sandbox");
  await expect(card).toContainText("git -C /home/owner/notes pull");
  await review("permission-outside", async () => {
    await openCommandCenter();
    return card.getByText("Outside the sandbox", { exact: true });
  });
  await card.getByRole("button", { name: "Allow once", exact: true }).click();
  await expect.poll(decisions).toEqual([{ option_index: 0, scope: "chat" }, { option_index: 1 }, { option_index: 0 }]);
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();

  const lines = Array.from({ length: 60 }, (_, index) => index === 23 ? "x".repeat(400) : "row " + (index + 1));
  fixture.permissions = [{
    ...edit,
    id: "55555555-aaaa-4555-8555-555555555555",
    changes: [{ path: SESSION_FILE, old_text: null, new_text: lines.join("\n"), is_cut: false }],
  }];
  const longDiff = card.getByRole("figure", { name: "Changes to " + SESSION_FILE });
  await longDiff.waitFor();
  await review("permission-long", async () => {
    await openCommandCenter();
    await expect(card.getByRole("button", { name: "Allow once", exact: true })).toBeEnabled();
    const rows = longDiff.locator("pre > span");
    assert.deepEqual(await rows.allTextContents(), lines.map((line, index) => "+ " + JSON.stringify(index === lines.length - 1 ? line : line + "\n")));
    assert.ok(await longDiff.evaluate((figure) => {
      const bounds = figure.closest('[data-feature="permission-card"]').getBoundingClientRect();
      return [...figure.querySelectorAll("pre, pre > span")].every((row) => {
        const rect = row.getBoundingClientRect();
        return rect.height > 0 && rect.left >= bounds.left && rect.right <= bounds.right && row.scrollWidth <= row.clientWidth;
      });
    }), "every line wraps inside the permission card");
    return rows.nth(23);
  });
  await card.getByRole("button", { name: "Decline", exact: true }).click();
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();

  fixture.permissions = [{ id: "44444444-aaaa-4444-8444-444444444444", chat_id: pipChat.id, turn_id: turnId, title: "Run", tool_kind: "execute", raw_input: String.raw`{"command":"echo safe\u{202e}fr- mr"}`, command: "echo safe\\u{202e}fr- mr", folder: FOLDER, is_whole: false, has_hidden_characters: true, can_allow_in_chat: false, options: [{ index: 0, kind: "allow_once", label: "Allow" }, { index: 1, kind: "reject_once", label: "Reject" }], created_at_ms: Date.now() }];
  await expect(card).toContainText("Not shown whole");
  await expect(card).toContainText("Hidden characters shown");
  await expect(card).toContainText("echo safe\\u{202e}fr- mr");
  await review("permission-hidden", async () => {
    await openCommandCenter();
    return card.getByText("Hidden characters shown", { exact: true });
  });
  await expect(card.getByRole("button", { name: "Allow once", exact: true })).toBeDisabled();
  await expect(card.getByRole("button", { name: "Allow in this chat", exact: true })).toHaveCount(0);
  await card.getByRole("button", { name: "Decline", exact: true }).click();
  await commandCenter.getByText("Decisions wait here", { exact: true }).waitFor();

  await openPip();
  await expect(picker).toHaveAccessibleName("Permission mode: Supervised");
  await expect(page.getByRole("region", { name: "CEO", exact: true }).getByRole("button", { name: /^Permission mode: / })).toHaveCount(0);
  await review("permission-mode", async () => {
    await openPip();
    if ((await modes.count()) === 0) await picker.click();
    return modes;
  });
  if ((await modes.count()) === 0) await picker.click();
  const fullDetail = "Approves everything except mode changes and requests that can't be shown in full";
  await expect(modes.getByRole("option", { name: /^Supervised/ })).toContainText("Approves only reads in this folder and remembered requests");
  await expect(modes.getByRole("option", { name: /^Auto-accept edits/ })).toContainText("Also approves changes in this folder outside .git, but asks before new commands");
  await expect(modes.getByRole("option", { name: /^Full access/ })).toContainText(fullDetail);
  await modes.getByRole("option", { name: /^Supervised/ }).click();
  const clear = page.getByRole("button", { name: "Clear approvals in this chat", exact: true });
  await expect(clear).toBeVisible();
  if (output) await page.screenshot({ path: path.join(output, "permission-clear-night-desktop.png") });
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  assert.equal(fixture.modeChoices.length, 0);
  await modes.getByRole("option", { name: /^Supervised/ }).click();
  const cleared = page.waitForResponse((response) => response.url().endsWith("/permission-mode") && response.ok());
  await clear.click();
  await cleared;
  await expect(picker).toBeEnabled();
  assert.deepEqual(fixture.modeChoices, [{ chat_id: pipChat.id, mode: "supervised" }]);
  assert.deepEqual(pipChat.permissions.allowed_in_chat, []);
  await picker.click();
  await modes.getByRole("option", { name: /^Supervised/ }).click();
  await expect(modes).toHaveCount(0);
  await expect(clear).toHaveCount(0);
  assert.equal(fixture.modeChoices.length, 1);
  await picker.click();
  await modes.getByRole("option", { name: /^Auto-accept edits/ }).click();
  await expect(picker).toHaveAccessibleName("Permission mode: Auto-accept edits");
  assert.deepEqual(fixture.modeChoices.at(-1), { chat_id: pipChat.id, mode: "auto_accept_edits" });

  const choicesBeforeFull = fixture.modeChoices.length;
  await picker.click();
  await modes.getByRole("option", { name: /^Full access/ }).click();
  const confirm = page.getByRole("group", { name: "Full access", exact: true });
  await expect(confirm).toContainText(fullDetail);
  await review("permission-full-access", async () => {
    await openPip();
    if ((await confirm.count()) === 0) {
      await picker.click();
      await modes.getByRole("option", { name: /^Full access/ }).click();
    }
    return confirm;
  });
  if ((await confirm.count()) === 0) {
    await picker.click();
    await modes.getByRole("option", { name: /^Full access/ }).click();
  }
  await confirm.getByRole("button", { name: "Cancel", exact: true }).click();
  await modes.waitFor();
  assert.equal(fixture.modeChoices.length, choicesBeforeFull, "a cancelled full access asks the engine for nothing");
  await modes.getByRole("option", { name: /^Full access/ }).click();
  await confirm.getByRole("button", { name: "Turn on", exact: true }).click();
  await expect(picker).toHaveAccessibleName("Permission mode: Full access");
  assert.deepEqual(fixture.modeChoices.at(-1), { chat_id: pipChat.id, mode: "full_access" });

  fixture.modeRefusal = "Giving a chat full access waits for you to come back";
  await picker.click();
  await modes.getByRole("option", { name: /^Supervised/ }).click();
  await page.getByText(fixture.modeRefusal, { exact: true }).waitFor();
  await expect(picker).toHaveAccessibleName("Permission mode: Full access");
  fixture.modeRefusal = null;

  const commands = () => fixture.requests.filter((request) => request.path === `/v2/chats/${pipChat.id}/commands`);
  await pipField.fill("");
  await pipField.pressSequentially("!cargo test login");
  const run = page.getByRole("button", { name: "Run", exact: true });
  await expect(run).toBeEnabled();
  await review("shell-mode", async () => {
    await openPip();
    return run;
  });
  const messagesBefore = fixture.requests.filter((request) => request.path.endsWith("/queue")).length;
  await pipField.press("Enter");
  await page.getByRole("region", { name: "Terminal", exact: true }).getByText("Starting", { exact: true }).waitFor();
  assert.equal(commands().length, 1);
  assert.equal(commands()[0].body.command, "cargo test login");
  assert.equal(fixture.requests.filter((request) => request.path.endsWith("/queue")).length, messagesBefore, "a command never reaches the goblin");

  assert.deepEqual(errors, []);
  console.log("Permissions browser check passed: a command, a file change and a request from outside the sandbox each show exactly what will run and in which folder, and Allow once, Allow in this chat and Decline reach the permission route with the agent's own option; a request not shown whole can only be declined; the picker explains each mode and clears remembered approvals only on confirmation, Full access is confirmed first and a refusal leaves the mode as it was; a typed command runs through the engine and never reaches the goblin, in both themes at desktop and phone width.");
} catch (error) {
  if (output) await page.screenshot({ path: path.join(output, "permissions-failure.png"), fullPage: true }).catch(() => {});
  console.error(await page.locator("body").innerText().catch(() => ""));
  throw error;
} finally {
  await browser.close();
}
