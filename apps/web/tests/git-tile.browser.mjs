import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addGitHosting, addMergeTrain, TRAIN_HOLD_REASON } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const MINUTE_MS = 60_000;
const OPEN_IN_ORDER = [48, 112, 47, 45, 109];

const fixture = createFixtureController();
const { requests, chats } = fixture;
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const ceoTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [ceoTurn], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(ceoTurn.id, [{ seq: 1, turn_id: ceoTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);
addMergeTrain(fixture);
fixture.changes.set("atlas", {
  head: "4f".repeat(20),
  branch: "owner/export-docs",
  summary: " M docs/export.md\n",
  diff: ["diff --git a/docs/export.md b/docs/export.md", "--- a/docs/export.md", "+++ b/docs/export.md", "@@ -1,2 +1,3 @@", " # Export", "-Exports run in one pass.", "+Exports run in chunks.", "+Each chunk is written as it is rendered.", ""].join("\n"),
  truncated: false,
});
fixture.trains.get("atlas").hold = { reason: TRAIN_HOLD_REASON, held_at_ms: Date.now() - 30 * MINUTE_MS };
addGitHosting(fixture);
const hosting = fixture.gitHosting;
const pinned = structuredClone(hosting.listing);
const hostedPage = hosting.pages.get("atlas/48").page;
hostedPage.deploy_url = "https://preview.example.org/48";
fixture.fileContents.set("src/export.rs", [
  "use std::fs::File;", ...Array(8).fill(""), "    let mut out = File::create(path)?;",
  "    for chunk in rows.chunks(CHUNK_ROWS) {", "        out.write_all(&render(chunk))?;", "    }", "    Ok(())", "}",
].join("\n"));

const errors = [];
const gitCalls = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error") return;
  if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
  errors.push(message.text());
});
page.on("request", (request) => {
  const url = new URL(request.url());
  if (url.pathname.startsWith("/v2/git/")) gitCalls.push(`${request.method()} ${url.pathname}`);
  assert.ok(url.origin === origin || url.protocol === "data:" || url.protocol === "blob:", `the page never calls ${url.origin} itself`);
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="git"]').first();
const sectionButton = (name) => page.getByRole("button", { name: `Section: ${name}`, exact: true });
const pullRequests = page.getByRole("list", { name: "Pull requests", exact: true });
const issues = page.getByRole("list", { name: "Issues", exact: true });
const numbersOf = async (list) => (await list.getByRole("listitem").evaluateAll((items) => items.map((item) => item.firstElementChild.getAttribute("aria-label")))).map((label) => Number(/#(\d+)/.exec(label)[1]));
const chip = (group, name) => tile.getByRole("group", { name: group, exact: true }).getByRole("button", { name, exact: true });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui a, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function emptyStateOffset() {
  const state = document.querySelector('[data-feature="git"] [data-feature="empty-state"]');
  const pane = state.parentElement.closest(".overflow-auto").getBoundingClientRect();
  const parts = [...state.children].filter((child) => getComputedStyle(child).position !== "absolute").map((child) => child.getBoundingClientRect());
  const top = Math.min(...parts.map((part) => part.top));
  const bottom = Math.max(...parts.map((part) => part.bottom));
  const left = Math.min(...parts.map((part) => part.left));
  const right = Math.max(...parts.map((part) => part.right));
  return { x: Math.abs((left + right) / 2 - (pane.left + pane.right) / 2), y: Math.abs((top + bottom) / 2 - (pane.top + pane.bottom) / 2) };
}

const expectCentredEmpty = async (line) => {
  await tile.getByText(line, { exact: true }).waitFor();
  const offset = await page.evaluate(emptyStateOffset);
  assert.ok(offset.x < 2 && offset.y < 2, `${line}: the empty state sits in the middle of the space under the title, off by ${JSON.stringify(offset)}`);
};

const review = async (name, section, shown, prepare = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [
      ["desktop", DESKTOP],
      ["phone", PHONE],
    ]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await prepare();
      await shown().waitFor();
      const title = sectionButton(section);
      await expect(title, `${name} ${label}: the section menu is the title`).toBeVisible();
      if (label === "phone") assert.ok((await title.boundingBox()).y < 60, `${name}: on a phone the section menu sits in the top bar`);
      const chevron = title.locator("svg");
      await expect(chevron, `${name} ${label}: a chevron marks the title as a menu`).toBeVisible();
      const [titleBox, chevronBox] = [await title.boundingBox(), await chevron.boundingBox()];
      assert.ok(chevronBox.x + chevronBox.width > titleBox.x + titleBox.width - 12, `${name} ${label}: the chevron follows the section name`);
      await chevron.click();
      const sectionMenu = page.getByRole("menu", { name: "Section", exact: true });
      await expect(sectionMenu, `${name} ${label}: the chevron opens the section menu`).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(sectionMenu).toHaveCount(0);
      await expect(title).toBeFocused();
      await title.blur();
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

const chooseSection = async (from, to) => {
  await sectionButton(from).click();
  await page.getByRole("menu", { name: "Section", exact: true }).getByRole("menuitemradio", { name: to, exact: true }).click();
  await sectionButton(to).waitFor();
};

const refreshWith = async (listing) => {
  hosting.afterRefresh = listing;
  await tile.getByRole("button", { name: "Refresh", exact: true }).click();
  await expect.poll(() => hosting.refreshes).toBeGreaterThan(0);
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Git", exact: true }).click();

  await sectionButton("Pull requests").waitFor();
  await expect.poll(() => numbersOf(pullRequests), { message: "open pull requests of every project, most recent activity first" }).toEqual(OPEN_IN_ORDER);
  const first = pullRequests.getByRole("listitem").first().getByRole("button");
  await expect(first).toHaveAccessibleName(/^Stream the export so large files stop stalling, Atlas #48, open, .+, checks passed, 184 added, 32 removed$/);
  await review("git-pull-requests", "Pull requests", () => pullRequests);

  for (const [group, name, expected] of [
    ["State", "Merged", [41, 104]],
    ["State", "Closed", [39]],
    ["State", "Open", OPEN_IN_ORDER],
    ["Whose", "Mine", [47, 109]],
    ["Whose", "Goblins'", [48, 112]],
    ["Whose", "All", OPEN_IN_ORDER],
  ]) {
    await chip(group, name).click();
    await expect(chip(group, name)).toHaveAttribute("aria-pressed", "true");
    await expect.poll(() => numbersOf(pullRequests), { message: `${group} ${name}` }).toEqual(expected);
  }

  const views = tile.getByRole("button", { name: "Views: Recent", exact: true });
  await views.focus();
  await page.keyboard.press("ArrowDown");
  const viewMenu = page.getByRole("menu", { name: "Views", exact: true });
  await expect(viewMenu.getByRole("menuitemradio", { name: "Recent", exact: true })).toBeFocused();
  await expect(viewMenu.getByRole("menuitemradio", { name: "Recent", exact: true })).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(viewMenu).toHaveCount(0);
  await expect(views, "Escape returns to the chip").toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(viewMenu.getByRole("menuitemradio", { name: "Needs review", exact: true })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect.poll(() => numbersOf(pullRequests), { message: "the Needs review view" }).toEqual([48, 112, 45]);
  await tile.getByRole("button", { name: "Views: Needs review", exact: true }).click();
  await viewMenu.getByRole("menuitemradio", { name: "Recently merged", exact: true }).click();
  await expect(chip("State", "Merged"), "a view sets the state it is about").toHaveAttribute("aria-pressed", "true");
  await tile.getByRole("button", { name: "Views: Recently merged", exact: true }).click();
  await viewMenu.getByRole("menuitemradio", { name: "Failing checks", exact: true }).click();
  await expect.poll(() => numbersOf(pullRequests), { message: "the Failing checks view" }).toEqual([47]);
  await tile.getByRole("button", { name: "Views: Failing checks", exact: true }).click();
  await viewMenu.getByRole("menuitemradio", { name: "Recent", exact: true }).click();

  await tile.getByRole("button", { name: "Filters: All projects", exact: true }).click();
  await page.getByRole("menu", { name: "Filters", exact: true }).getByRole("menuitemradio", { name: "Studio", exact: true }).click();
  await expect.poll(() => numbersOf(pullRequests), { message: "one project" }).toEqual([112, 109]);
  await tile.getByRole("button", { name: "Filters: Studio", exact: true }).click();
  await page.getByRole("menu", { name: "Filters", exact: true }).getByRole("menuitemradio", { name: "All projects", exact: true }).click();

  await tile.getByRole("button", { name: "Search", exact: true }).click();
  const search = tile.getByRole("textbox", { name: "Search", exact: true });
  await expect(search).toBeFocused();
  await search.fill("#45");
  await expect.poll(() => numbersOf(pullRequests), { message: "a search by number" }).toEqual([45]);
  await search.fill("kubernetes");
  await tile.getByText("No matches", { exact: true }).waitFor();
  await search.fill("export stream");
  await expect.poll(() => numbersOf(pullRequests), { message: "a search by words of the title" }).toEqual([48]);
  await search.press("Escape");
  await expect(search).toHaveCount(0);
  await expect.poll(() => numbersOf(pullRequests), { message: "Escape clears the search" }).toEqual(OPEN_IN_ORDER);
  await review("git-search", "Pull requests", () => pullRequests, async () => {
    if ((await search.count()) === 0) await tile.getByRole("button", { name: "Search", exact: true }).click();
    await search.fill("export stream");
    await expect.poll(() => numbersOf(pullRequests)).toEqual([48]);
  });

  await first.click();
  const pullRequest = page.locator('[data-feature="pull-request-page"]');
  await pullRequest.getByRole("heading", { name: "Stream the export so large files stop stalling", exact: true }).waitFor();
  await expect(first).toHaveAttribute("aria-current", "true");
  await pullRequest.getByText("Streams the export in chunks", { exact: false }).waitFor();
  await expect(pullRequest.getByRole("button", { name: "Export speed", exact: true }), "the quest that made it").toBeVisible();
  await expect(pullRequest.getByRole("group", { name: "Checks", exact: true }).getByRole("img")).toHaveCount(3);
  const diff = pullRequest.getByRole("group", { name: "Changes to src/export.rs", exact: true });
  await diff.waitFor();
  assert.equal(await diff.locator(".bg-added").count(), 3);
  assert.equal(await diff.locator(".bg-removed").count(), 1);
  await pullRequest.getByText("Tried it on the 2 GB sample and it finishes.", { exact: true }).waitFor();
  await expect(pullRequest.getByRole("link", { name: "Open on GitHub", exact: true })).toHaveAttribute("href", "https://github.com/acme/atlas/pull/48");

  await expect(pullRequest.getByRole("link", { name: "Open test" })).toHaveAttribute("href", hostedPage.checks[0].url);
  await expect(pullRequest.getByRole("link", { name: "Open deploy" })).toHaveAttribute("href", hostedPage.deploy_url);
  await diff.getByRole("button", { name: "Add a note on line 11", exact: true }).click();
  const note = pullRequest.getByRole("textbox", { name: "Note on line 11", exact: true });
  await note.fill("Keep the chunk size in one constant");
  await note.press("Enter");
  await diff.getByText("Keep the chunk size in one constant", { exact: true }).waitFor();
  const sent = requests.filter((request) => request.path === "/v2/chats/ceo-chat/queue");
  assert.equal(sent.length, 1, "a line note goes to the CEO once");
  assert.equal(sent[0].body.text, "Note on acme/atlas#48 at 4f4f4f4, src/export.rs line 11: Keep the chunk size in one constant");
  assert.deepEqual(
    gitCalls.filter((call) => !call.startsWith("GET ")),
    [],
    "reading a pull request and noting a line writes nothing to GitHub",
  );
  await review("git-pull-request", "Pull requests", () => pullRequest);
  await pullRequest.getByRole("button", { name: "Whole file", exact: true }).click();
  await diff.getByText("use std::fs::File;").waitFor();
  await diff.getByRole("button", { name: "Add a note on line 11", exact: true }).click();
  await diff.getByRole("button", { name: "End note on line 13", exact: true }).click();
  const range = diff.getByRole("textbox", { name: "Note on lines 11-13" });
  await range.fill("Check the last chunk");
  await range.press("Enter");
  await diff.getByText("Check the last chunk").waitFor();
  const queued = requests.filter((request) => request.path === "/v2/chats/ceo-chat/queue");
  assert.equal(queued.length, 2);
  assert.equal(queued[1].body.text, "Note on acme/atlas#48 at 4f4f4f4, src/export.rs lines 11-13: Check the last chunk");
  const fileReads = () => gitCalls.filter((call) => call.endsWith("/file")).length;

  await page.setViewportSize(PHONE);
  await expect(pullRequests, "on a phone the page covers the list").toBeHidden();
  await page.getByRole("button", { name: /^Pull requests/ }).first().click();
  await pullRequests.waitFor();
  await page.setViewportSize(DESKTOP);

  hostedPage.deploy_url = null;
  const hostedRead = hosting.pages.get("atlas/48");
  hostedRead.error = "GitHub could not be reached";
  hostedPage.diff = [
    "diff --git a/src/export.rs b/src/export.rs", "--- a/src/export.rs", "+++ b/src/export.rs", "@@ -0,0 +2,99 @@",
    ...Array(99).fill("+export"),
    "diff --git a/src/next.rs b/src/next.rs", "--- a/src/next.rs", "+++ b/src/next.rs", "@@ -1 +1 @@", "-before", "+after", "",
  ].join("\n");
  fixture.fileContents.set("src/export.rs", ["first file", ...Array(99).fill("export")].join("\n"));
  fixture.fileContents.set("src/next.rs", "after\nsecond file");
  const initialReads = fileReads();
  await first.click();
  await expect(pullRequest.getByText("Deploy unavailable", { exact: true })).toBeVisible();
  await expect(pullRequest.getByRole("link", { name: "Open deploy" })).toHaveCount(0);
  await diff.getByText("first file", { exact: true }).waitFor();
  const next = pullRequest.getByText("src/next.rs", { exact: true });
  await expect(next).not.toBeInViewport();
  assert.equal(fileReads() - initialReads, 1, "only the visible file is fetched");
  await next.scrollIntoViewIfNeeded();
  await pullRequest.getByText("second file", { exact: true }).waitFor();
  assert.equal(fileReads() - initialReads, 2);
  await pullRequest.getByRole("button", { name: "Unified", exact: true }).first().click();
  await diff.getByRole("button", { name: "Add a note on line 11", exact: true }).click();
  await diff.getByRole("button", { name: "End note on line 13", exact: true }).click();
  await range.fill("Draft from the old revision");
  hostedRead.error = null;
  hostedPage.head = "ab".repeat(20);
  await pullRequest.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(pullRequest.getByRole("button", { name: "Retry", exact: true })).toHaveCount(0);
  await expect(pullRequest.getByRole("button", { name: "Send note" })).toHaveCount(0);
  await expect(pullRequest.getByText("Note closed because the pull request changed")).toBeVisible();
  assert.equal(requests.filter((request) => request.path === "/v2/chats/ceo-chat/queue").length, 2);
  await diff.getByRole("button", { name: "Add a note on line 11", exact: true }).click();
  await diff.getByRole("button", { name: "End note on line 13", exact: true }).click();
  await expect(range).toHaveValue("");
  await range.fill("Check this revision");
  hostedPage.head = "cd".repeat(20);
  await range.press("Enter");
  await expect(pullRequest.getByText("Note closed because the pull request changed")).toBeVisible();
  await expect(range).toHaveCount(0);
  assert.equal(requests.filter((request) => request.path === "/v2/chats/ceo-chat/queue").length, 2);
  await page.setViewportSize(PHONE);
  await page.getByRole("button", { name: /^Pull requests/ }).first().click();
  await pullRequests.waitFor();
  await page.setViewportSize(DESKTOP);

  const staleAt = Date.now() - 12 * MINUTE_MS;
  await refreshWith({ ...pinned, fetched_at_ms: staleAt, error: "GitHub's rate limit was reached" });
  const staleLine = tile.getByRole("alert").filter({ hasText: "GitHub's rate limit was reached, rows from 12 minutes ago" });
  await staleLine.waitFor();
  await expect.poll(() => numbersOf(pullRequests), { message: "stale rows stay in view" }).toEqual(OPEN_IN_ORDER);
  assert.ok(gitCalls.includes("POST /v2/git/refresh"));
  await review("git-stale", "Pull requests", () => staleLine);

  await refreshWith({ pull_requests: [], issues: [], fetched_at_ms: null, error: "The GitHub CLI is not signed in" });
  await tile.getByRole("alert").filter({ hasText: /^The GitHub CLI is not signed in/ }).waitFor();
  await expect(pullRequests, "a first read that failed shows no rows").toHaveCount(0);
  await expect(tile.getByText("Pull requests show here", { exact: true }), "and no empty panel over the reason").toHaveCount(0);

  await refreshWith({ pull_requests: [], issues: [], fetched_at_ms: Date.now(), error: null });
  await tile.getByText("Pull requests show here", { exact: true }).waitFor();
  await review("git-empty", "Pull requests", () => tile.getByText("Pull requests show here", { exact: true }), () => expectCentredEmpty("Pull requests show here"));
  await chooseSection("Pull requests", "Issues");
  for (const [viewport, crewCount] of [
    [DESKTOP, 1],
    [PHONE, 0],
  ]) {
    await page.setViewportSize(viewport);
    await expect(crew).toHaveCount(crewCount);
    await expectCentredEmpty("Issues show here");
  }
  await page.setViewportSize(DESKTOP);
  await chooseSection("Issues", "Pull requests");

  hosting.routeFailures.set("/v2/git/pull-requests", [500, "The controller did not answer"]);
  await refreshWith(pinned);
  await tile.getByRole("alert").filter({ hasText: "The controller did not answer" }).waitFor();
  hosting.routeFailures.clear();
  await tile.getByRole("alert").filter({ hasText: "The controller did not answer" }).getByRole("button", { name: "Retry", exact: true }).click();
  await expect.poll(() => numbersOf(pullRequests), { message: "a retry after a failed read brings the rows back" }).toEqual(OPEN_IN_ORDER);

  await sectionButton("Pull requests").focus();
  await page.keyboard.press("ArrowDown");
  const sectionMenu = page.getByRole("menu", { name: "Section", exact: true });
  await expect(sectionMenu.getByRole("menuitemradio", { name: "Pull requests", exact: true })).toBeFocused();
  await page.keyboard.press("End");
  await expect(sectionMenu.getByRole("menuitemradio", { name: "Changes", exact: true })).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(sectionMenu.getByRole("menuitemradio", { name: "Issues", exact: true })).toBeFocused();
  await page.keyboard.press("Enter");
  await sectionButton("Issues").waitFor();
  await expect.poll(() => numbersOf(issues), { message: "open issues, most recent first" }).toEqual([50, 115, 44]);
  await expect(issues.getByRole("listitem").first().getByRole("link")).toHaveAccessibleName(/^Export stalls on files over a gigabyte, Atlas #50, open, .+, 6 comments, bug, export$/);
  await expect(chip("Whose", "Goblins'"), "goblins do not file issues").toHaveCount(0);
  await review("git-issues", "Issues", () => issues);
  await chip("State", "Closed").click();
  await expect.poll(() => numbersOf(issues), { message: "closed issues" }).toEqual([30]);

  await chooseSection("Issues", "Merge train");
  const train = tile.getByRole("region", { name: "Merge train", exact: true });
  await train.getByText(`: ${TRAIN_HOLD_REASON}`, { exact: false }).waitFor();
  await expect(train.getByRole("link", { name: "Pull request of Sign-in session expiry", exact: true })).toHaveAttribute("href", "https://github.com/acme/atlas/pull/44");
  await expect(train.getByRole("img", { name: "Checks failed", exact: true })).toHaveCount(1);
  await review("git-merge-train", "Merge train", () => train);
  const atlasTrain = train.getByRole("group", { name: "Atlas", exact: true });
  await atlasTrain.getByRole("button", { name: "Release train" }).click();
  await atlasTrain.getByRole("button", { name: "Release", exact: true }).click();
  await atlasTrain.getByRole("button", { name: "Hold train" }).click();
  await atlasTrain.getByRole("textbox", { name: "Hold reason" }).fill("Wait for the release");
  await page.keyboard.press("Enter");
  await expect(atlasTrain.locator("bdi").filter({ hasText: "Wait for the release" })).toBeVisible();
  assert.deepEqual(requests.filter(({ path }) => path.includes("/merge-train/")), [
    { path: "/v2/projects/atlas/merge-train/release", body: {} },
    { path: "/v2/projects/atlas/merge-train/hold", body: { reason: "Wait for the release" } },
  ]);

  await chooseSection("Merge train", "Changes");
  await tile.getByRole("group", { name: "Projects", exact: true }).getByRole("button", { name: "Atlas /projects/atlas", exact: true }).click();
  const changes = tile.getByRole("group", { name: "Changes", exact: true });
  await changes.getByRole("button", { name: /^export\.md/ }).click();
  const workingDiff = page.locator('[data-feature="git-diff"]').getByRole("group", { name: "Changes to docs/export.md", exact: true });
  await workingDiff.waitFor();
  await review("git-changes", "Changes", () => workingDiff);

  await chooseSection("Changes", "Pull requests");
  await expect.poll(() => numbersOf(pullRequests), { message: "the section menu returns to the list" }).toEqual(OPEN_IN_ORDER);

  assert.deepEqual(errors, []);
  console.log(
    "Git tile browser check passed against the fixture controller: the section menu in the title by pointer and keyboard, pull requests of every project with state, whose, view, project and search filters, a pull request page whose line note goes to the CEO and never to GitHub, stale, failed, signed-out and empty reads, issues, a held merge train with pull request links and checks, changes, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "git-tile-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
