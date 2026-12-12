import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addQuestHistory, addQuestWork, QUEST_HEAD, QUEST_PROJECT } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const OPERATION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const POLLED = { timeout: 15_000 };

const fixture = createFixtureController();
const { requests, chats, gates } = fixture;
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const ceoTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [ceoTurn], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(ceoTurn.id, [{ seq: 1, turn_id: ceoTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);
addQuestWork(fixture);
fixture.fileContents.set("src/auth/session.rs", [
  "use crate::auth::token::Token;",
  "",
  "pub struct Session {",
  "    token: Token,",
  "    refresh_at: u64,",
  "}",
  "impl Session {",
  "    pub fn new(token: Token) -> Self {",
  "        let refresh_at = token.expiry().saturating_sub(60);",
  '        tracing::debug!(refresh_at, "session refresh scheduled");',
  "        Self { token, refresh_at }",
  "    }",
  "}",
  "",
].join("\n"));
fixture.fileContents.set("src/auth/token.rs", "use crate::Token;\n\npub fn expiry(token: &Token) -> u64 {\n    token.expiry\n}\n");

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
const tile = page.locator('[data-feature="git"]').first();
const detail = page.locator('[data-feature="git-diff"]').first();
const changes = tile.getByRole("group", { name: "Changes", exact: true });
const history = tile.getByRole("group", { name: "History", exact: true });
const sent = (kind) => requests.filter((request) => request.path === `/v2/projects/${QUEST_PROJECT}/${kind}`);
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

const review = async (name, shown, widths = ["desktop", "phone"]) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]].filter(([width]) => widths.includes(width))) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await shown().waitFor();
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

const openChanges = async () => {
  await page.getByRole("button", { name: "Section: Pull requests", exact: true }).click();
  await page.getByRole("menuitemradio", { name: "Changes", exact: true }).click();
};

const openQuestWorktree = async () => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Git", exact: true }).click();
  await openChanges();
  const quests = tile.getByRole("group", { name: "Quests", exact: true });
  await quests.getByRole("button", { name: "Login timeout fix Atlas", exact: true }).click();
  await changes.waitFor();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Git", exact: true }).click();
  await openChanges();
  await tile.getByRole("group", { name: "Projects", exact: true }).getByRole("button", { name: "Atlas /projects/atlas", exact: true }).waitFor();
  await expect(tile.getByRole("group", { name: "Projects", exact: true }).getByRole("button", { name: /Login timeout fix/ }), "a quest's worktree is not a second project").toHaveCount(0);
  await review("git-chooser", () => tile.getByRole("group", { name: "Quests", exact: true }));
  await tile.getByRole("group", { name: "Quests", exact: true }).getByRole("button", { name: "Login timeout fix Atlas", exact: true }).click();

  const changeRow = (letter, name, folder, counts = "") => `${letter}${name}${folder}${counts}`;
  await expect(changes.getByRole("button")).toHaveText([changeRow("M", "session.rs", "src/auth", "+2-1"), changeRow("N", "refresh.rs", "src/auth"), changeRow("D", "legacy.rs", "src", "+0-2")]);
  await changes.getByRole("button", { name: "session.rs, modified, 2 added, 1 removed", exact: true }).waitFor();
  await expect(tile.getByText("Login timeout fix", { exact: true }).first()).toBeVisible();
  await history.getByText("History is not reported yet", { exact: true }).waitFor();
  await detail.getByText("Diffs show here", { exact: true }).waitFor();
  const commitGroup = tile.getByRole("group", { name: "Commit", exact: true });
  const commitKey = commitGroup.getByRole("button", { name: "Commit", exact: true });
  await expect(commitKey, "nothing commits before it is described").toBeDisabled();
  await review("git-changes", () => changes);

  await detail.getByRole("button", { name: "Open change", exact: true }).click();
  await expect(changes.getByRole("button", { name: /^session\.rs/ })).toHaveAttribute("aria-current", "true");
  const lines = detail.getByRole("group", { name: "Changes to src/auth/session.rs", exact: true });
  await lines.waitFor();
  await expect(lines.getByText("6 unchanged lines", { exact: true })).toBeVisible();
  assert.equal(await lines.locator(".bg-added").count(), 2);
  assert.equal(await lines.locator(".bg-removed").count(), 1);
  const addedToken = await page.evaluate(() => {
    const probe = document.createElement("div");
    probe.style.background = "var(--color-added)";
    document.body.append(probe);
    const color = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return color;
  });
  assert.equal(await lines.locator(".bg-added").first().evaluate((row) => getComputedStyle(row).backgroundColor), addedToken, "an added line wears the added token");
  await expect(detail.getByText("Editing and notes are not reported yet", { exact: true })).toBeVisible();
  await expect(detail.getByRole("button", { name: "Edit", exact: true }), "editing is absent while the engine does not serve it").toHaveCount(0);
  await expect(lines.getByRole("button"), "notes are absent while the engine does not serve them").toHaveCount(0);
  await review("git-diff", () => lines);
  const view = (name) => detail.getByRole("button", { name, exact: true });
  await expect(detail.getByText("/worktrees/task-login-fix/src/auth/session.rs")).toBeVisible();
  await expect(view("Open in editor")).toHaveCount(0);
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await view("Copy path").click();
  await detail.getByText("Copied", { exact: true }).waitFor();
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "/worktrees/task-login-fix/src/auth/session.rs");
  await view("Split").click();
  await expect(lines.getByText("Before", { exact: true })).toBeVisible();
  await expect(lines.getByText("After", { exact: true })).toBeVisible();

  await changes.getByRole("button", { name: /^refresh\.rs/ }).click();
  const added = detail.getByRole("group", { name: "Changes to src/auth/refresh.rs", exact: true });
  await expect(added.locator(".bg-added")).toHaveCount(3);
  await expect(view("Split")).toHaveAttribute("aria-pressed", "true");
  await changes.getByRole("button", { name: /^legacy\.rs/ }).click();
  await expect(detail.getByRole("group", { name: "Changes to src/legacy.rs", exact: true }).locator(".bg-removed")).toHaveCount(2);

  await page.getByRole("button", { name: "Close tile", exact: true }).click();
  fixture.notes.set(QUEST_PROJECT, []);
  fixture.editing.set(QUEST_PROJECT, true);
  addQuestHistory(fixture);
  const hiddenPaths = [
    ["bidi\u202ename.rs", "bidi\\u{202e}name.rs"],
    ["zero\u200bwidth.rs", "zero\\u{200b}width.rs"],
    ["odd\\nname.rs", "odd\\u{a}name.rs"],
  ];
  for (const [name] of hiddenPaths) fixture.changes.get(QUEST_PROJECT).summary += ' M "src/' + name + '"\n';
  await openQuestWorktree();
  for (const [, escaped] of hiddenPaths) {
    await changes.getByRole("button", { name: escaped }).click();
    await expect(detail.getByRole("heading", { name: "src/" + escaped, exact: true })).toBeVisible();
    await expect(detail.getByText("/worktrees/task-login-fix/src/" + escaped, { exact: true })).toBeVisible();
    await expect(view("Copy path")).toHaveCount(0);
    await expect(detail.getByText("Path contains hidden characters")).toBeVisible();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "/worktrees/task-login-fix/src/auth/session.rs");
  }

  await expect(history.getByRole("button")).toHaveText([/^Read the token expiry once4f2a91cPip2h ago$/, /^Start the login timeout fix9c1e44bMoss1d ago$/]);
  await expect(history.getByText("goblins-bot"), "a commit a named goblin made shows its name, not the author").toHaveCount(0);
  await history.getByRole("button", { name: /^Read the token expiry once/ }).click();
  await expect(detail.getByRole("heading", { name: "Read the token expiry once", exact: true })).toBeVisible();
  await expect(detail.getByRole("group", { name: "Changes to src/auth/token.rs", exact: true }).locator(".bg-added")).toHaveCount(1);
  await expect(detail.getByRole("button", { name: "Split", exact: true })).toHaveAttribute("aria-pressed", "true");
  await view("Whole file").click();
  await expect(detail.getByText("use crate::Token;", { exact: true })).toBeVisible();
  await view("Split").click();
  await review("git-history", () => detail.getByRole("group", { name: "Changes to src/auth/token.rs", exact: true }));

  await changes.getByRole("button", { name: /^session\.rs/ }).click();
  await expect(detail.getByText(/not reported yet/)).toHaveCount(0);
  await expect(view("Split")).toHaveAttribute("aria-pressed", "true");
  await view("Unified").click();
  await lines.getByRole("button", { name: "Add a note on line 9", exact: true }).click();
  const note = lines.getByRole("textbox", { name: "Note on line 9", exact: true });
  await expect(note).toBeFocused();
  await note.fill("Why sixty seconds?");
  await note.press("Enter");
  await expect(lines.getByText("Why sixty seconds?", { exact: true })).toBeVisible();
  const [noted] = sent("notes");
  assert.match(noted.body.operation_id, OPERATION_ID);
  assert.deepEqual({ ...noted.body, operation_id: "id" }, { operation_id: "id", path: "src/auth/session.rs", line: 9, head: QUEST_HEAD, text: "Why sixty seconds?" });

  for (const [mode, start, end, shot] of [["Unified", 7, 9, "unified"], ["Split", 9, 10, "split"], ["Whole file", 1, 4, "whole-file"]]) {
    await view(mode).click();
    await expect(view(mode)).toHaveAttribute("aria-pressed", "true");
    if (mode === "Whole file") {
      await lines.getByText("use crate::auth::token::Token;", { exact: true }).waitFor();
      await expect(lines.locator(".bg-added")).toHaveCount(2);
      await expect(lines.locator(".bg-removed")).toHaveCount(0);
      await expect(lines.getByText(/unchanged lines/)).toHaveCount(0);
    }
    const firstLine = lines.getByRole("button", { name: `Add a note on line ${start}`, exact: true });
    if (mode === "Split") {
      const lineTop = await firstLine.evaluate((button) => {
        const number = document.createRange();
        number.selectNodeContents(button);
        return number.getBoundingClientRect().top - button.getBoundingClientRect().top;
      });
      assert.ok(lineTop < 8, "line numbers align with the first row of wrapped code");
    }
    await firstLine.click();
    await lines.getByRole("button", { name: `End note on line ${end}`, exact: true }).click();
    const range = lines.getByRole("textbox", { name: `Note on lines ${start}-${end}`, exact: true });
    const message = `Review lines ${start} to ${end}`;
    await range.fill(message);
    await range.press("Enter");
    await review(`git-${shot}`, () => lines.getByText(message, { exact: true }));
    if (output) {
      await tile.getByRole("button", { name: "Maximize", exact: true }).click();
      await lines.getByText(message, { exact: true }).waitFor();
      await settle();
      await page.screenshot({ path: path.join(output, `git-${shot}-wide.png`) });
      await tile.getByRole("button", { name: "Restore", exact: true }).click();
    }
    const request = sent("notes").at(-1);
    assert.deepEqual({ ...request.body, operation_id: "id" }, { operation_id: "id", path: "src/auth/session.rs", line: start, end_line: end, head: QUEST_HEAD, text: message });
  }
  await lines.getByRole("button", { name: "Add a note on line 6", exact: true }).click();
  await lines.getByRole("button", { name: "End note on line 2", exact: true }).click();
  await lines.getByRole("textbox", { name: "Note on lines 2-6" }).press("Escape");
  await expect(lines.getByRole("textbox")).toHaveCount(0);
  assert.equal(sent("notes").length, 4);
  await view("Unified").click();
  await page.evaluate(() => {
    window.opened = [];
    window.__TAURI_INTERNALS__ = { invoke: async (command, args) => {
      window.opened.push([command, args]);
      if (args.action === "editor") throw "Editor unavailable";
    } };
  });
  await changes.getByRole("button", { name: /^refresh\.rs/ }).click();
  await view("Open in editor").click();
  await detail.getByText("Editor unavailable").waitFor();
  await view("Show in folder").click();
  await expect(detail.getByText("Editor unavailable")).toHaveCount(0);
  assert.deepEqual(await page.evaluate(() => window.opened), ["editor", "reveal"].map((action) => [
    "open_project_file", { projectId: QUEST_PROJECT, path: "src/auth/refresh.rs", action },
  ]));
  await page.evaluate(() => { delete window.__TAURI_INTERNALS__; });
  await changes.getByRole("button", { name: /^session\.rs/ }).click();

  await detail.getByRole("button", { name: "Edit", exact: true }).click();
  const editor = detail.getByRole("textbox", { name: "Edit src/auth/session.rs", exact: true });
  await review("git-edit", () => editor, ["desktop"]);
  const original = await editor.inputValue();
  await expect(detail.getByRole("button", { name: "Save", exact: true }), "an unchanged file is not saved").toBeDisabled();
  await editor.fill(`${original}// checked\n`);
  await detail.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor).toHaveCount(0);
  const [saved] = sent("file");
  assert.match(saved.body.operation_id, OPERATION_ID);
  assert.equal(saved.body.expected_sha256, createHash("sha256").update(original).digest("hex"), "an edit is bound to the revision it was made on");
  assert.equal(gates.find((gate) => gate.id === "verify-login").status, "stale");
  await expect(commitGroup, "an edit takes away the check that allowed a commit").toHaveCount(0, POLLED);

  gates.push({ ...gates.find((gate) => gate.id === "verify-login"), id: "verify-again", status: "passed", verified_fingerprint: "tree-edited", updated_at_ms: 3 });
  await commitKey.waitFor(POLLED);
  await expect(commitKey).toBeDisabled();
  await commitGroup.getByRole("textbox", { name: "New branch", exact: true }).fill("fix/login-timeout");
  await commitGroup.getByRole("textbox", { name: "Message", exact: true }).fill("Refresh a minute before expiry");
  await expect(commitKey).toBeEnabled();
  await commitKey.click();
  await tile.getByText("Committed on fix/login-timeout", { exact: true }).waitFor();
  const [committed] = sent("commit");
  assert.match(committed.body.operation_id, OPERATION_ID);
  assert.deepEqual({ ...committed.body, operation_id: "id" }, { operation_id: "id", branch: "fix/login-timeout", message: "Refresh a minute before expiry", expected_fingerprint: "tree-edited" });
  await expect(commitGroup).toHaveCount(0, POLLED);

  fixture.changes.set(QUEST_PROJECT, { head: fixture.head, branch: "fix/login-timeout", summary: "", diff: "", truncated: false });
  gates.push({ ...gates.find((gate) => gate.id === "verify-login"), id: "verify-commit", status: "passed", head: fixture.head, verified_fingerprint: "tree-committed", updated_at_ms: 4 });
  await changes.getByText("No changes", { exact: true }).waitFor(POLLED);
  const shipGroup = tile.getByRole("group", { name: "Ship", exact: true });
  await shipGroup.waitFor(POLLED);
  await shipGroup.getByRole("textbox", { name: "Title", exact: true }).fill("Refresh the login a minute early");
  await shipGroup.getByRole("button", { name: "Ship", exact: true }).click();
  await tile.getByText("Pull request opened", { exact: true }).waitFor();
  assert.equal(await tile.getByRole("link", { name: "Open", exact: true }).getAttribute("href"), "https://example.org/pull/42");
  const [shipped] = sent("ship");
  assert.deepEqual({ ...shipped.body, operation_id: "id" }, { operation_id: "id", gate_id: "verify-commit", title: "Refresh the login a minute early", body: "", draft: true });
  await review("git-merge", () => tile.getByRole("group", { name: "Merge", exact: true }), ["desktop"]);

  await tile.getByRole("group", { name: "Merge", exact: true }).getByRole("button", { name: "Merge", exact: true }).click();
  await tile.getByText("Merged", { exact: true }).waitFor();
  const [merged] = sent("merge");
  assert.deepEqual(
    { ...merged.body, operation_id: "id" },
    { operation_id: "id", ship_operation_id: shipped.body.operation_id, gate_id: "verify-commit", expected_head: fixture.head, auto: false, ready: true },
  );
  await expect(tile.getByRole("group", { name: /^(Commit|Ship|Merge)$/ }), "a merged pull request offers nothing more").toHaveCount(0);
  assert.deepEqual([sent("commit").length, sent("ship").length, sent("merge").length], [1, 1, 1], "each press sends its operation once");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(history.getByRole("button").first()).toHaveCSS("transition-duration", "0s");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  fixture.isOffline = true;
  const failure = tile.getByRole("alert");
  await failure.waitFor({ timeout: 20_000 });
  await expect(changes.getByText("No changes", { exact: true })).toBeVisible();
  fixture.isOffline = false;
  await failure.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(failure).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    "Git browser check passed against the fixture controller: projects and quest worktrees offered apart, changes with status letters and counts, the diff of a change, a new file and a removed one, history and editing and notes not reported until served, then a commit's diff, a note on a line, a revision-bound edit that takes away the check, commit, ship and merge each pressed once where the engine allows it, a failed read, reduced motion, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "git-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
