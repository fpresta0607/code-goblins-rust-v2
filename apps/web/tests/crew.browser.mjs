import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { crewColumns } from "../src/ui/crew-grid-layout.ts";
import { addShowsWork, RETRY_EXPLAIN, WAITING_CREW } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const SQUARE = 136;
const GAP = 12;
const POLL_INTERVAL_MS = Number(/POLL_INTERVAL_MS = (\d+)/.exec(readFileSync(new URL("../src/shell/use-shell-data.ts", import.meta.url), "utf8"))[1]);
const POLLS = 3;
const FEW = 5;

const fixture = createFixtureController();
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const { crew } = addShowsWork(fixture);

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const openPage = async (controller) => {
  const opened = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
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

const sidebar = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="crew"]');
const grid = tile.getByRole("group", { name: "Crew", exact: true });
const squares = grid.locator("[data-square]");
const square = (index) => grid.locator(`[data-square="${index}"]`);
const setTheme = (theme, on = page) => on.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = async () => {
  await page.waitForFunction(() => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim())));
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await page.waitForFunction(() => [...document.images].every((image) => image.complete));
};
const boxes = () => squares.evaluateAll((elements) => elements.map((element) => ({ label: element.getAttribute("aria-label"), x: Math.round(element.getBoundingClientRect().x), y: Math.round(element.getBoundingClientRect().y) })));
const rowLengths = (placed) => Object.values(Object.groupBy(placed, (box) => box.y)).map((row) => row.length);
const gridWidth = () => grid.evaluate((element) => element.clientWidth);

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

const readsOver = async (on, controller, members) => {
  const from = controller.reads.length;
  const start = Date.now();
  const polls = ["/v2/tasks", "/v2/chats", "/v2/shows"];
  await on.waitForResponse(() => {
    const reads = controller.reads.slice(from);
    return polls.every((path) => reads.filter((read) => read.path === path).length >= POLLS);
  }, { timeout: (POLLS + 2) * POLL_INTERVAL_MS });
  const mostPolls = Math.floor((Date.now() - start) / POLL_INTERVAL_MS) + 1;
  const paths = controller.reads.slice(from).map((read) => read.path);
  const ids = new Set(members.flatMap((member) => [member.chatId, member.questId]));
  return {
    mostPolls,
    chats: paths.filter((read) => read === "/v2/chats").length,
    shows: paths.filter((read) => read === "/v2/shows").length,
    oneGoblin: paths.filter((read) => read.split("/").some((part) => ids.has(part))),
    pictures: paths.filter((read) => read.startsWith("/v2/shows/pictures/")),
  };
};

const checkSessions = async (count, viewport, theme) => {
  const controller = createFixtureController();
  controller.permissions = [];
  controller.question.answer = { kind: "skip" };
  controller.isScriptingTurns = true;
  const everyone = addShowsWork(controller).crew;
  const dropped = new Set(everyone.slice(count).flatMap((member) => [member.chatId, member.questId]));
  for (const list of [controller.chats, controller.tasks]) list.splice(0, list.length, ...list.filter((item) => !dropped.has(item.id)));
  controller.permissions = controller.permissions.filter((permission) => !dropped.has(permission.chat_id));
  const [builder, reviewer, idle] = everyone;
  const [quest, review, queued] = controller.tasks;
  quest.steps.push(...review.steps);
  controller.tasks.splice(1, 1);
  queued.steps = [];
  queued.title = "Queued quest";
  const idleChat = controller.chats.find((chat) => chat.id === idle.chatId);
  idleChat.turns[0].state = "cancelled";
  const sessionPage = await openPage(controller);
  try {
    await sessionPage.setViewportSize(viewport);
    await sessionPage.goto(origin);
    await sessionPage.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
    await setTheme(theme, sessionPage);
    const isPhone = viewport === PHONE;
    const launch = async () => {
      await sessionPage.getByRole("button", { name: isPhone ? "New tile" : "Search", exact: true }).click();
      await sessionPage.locator('[data-feature="launcher"]').getByRole("button", { name: "Goblin", exact: true }).click();
    };
    await launch();
    const cells = sessionPage.locator('[data-feature="crew"] [data-square]');
    await expect(cells).toHaveCount(count);
    await expect(cells.nth(0)).toContainText("What a session refresh is");
    await expect(cells.nth(1)).toContainText("Review");
    await expect(cells.nth(2)).not.toHaveAccessibleName(/, working/);
    const reads = await readsOver(sessionPage, controller, everyone);
    const opened = sessionPage.locator('[data-feature="goblin"]');
    for (const [index, member] of [builder, reviewer, idle].entries()) {
      if (isPhone && index > 0) await launch();
      const title = member === idle ? idle.quest : quest.title;
      await expect(cells.nth(index)).toHaveAccessibleName(new RegExp(`^${title}, ${member.name},`));
      await cells.nth(index).click();
      await expect(opened).toBeVisible();
      await expect(sessionPage.getByRole("textbox", { name: `Message ${member.name}`, exact: true })).toBeVisible();
      if (isPhone) await expect(sessionPage.locator("header").getByText(title, { exact: true })).toBeVisible();
      else {
        await expect(opened.getByRole("heading", { name: title, exact: true })).toBeVisible();
        await opened.getByRole("button", { name: "Close tile", exact: true }).click();
      }
    }
    assert.deepEqual(controller.requests, []);
    return reads;
  } finally {
    await sessionPage.close();
  }
};

const picture = async (name) => {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.screenshot({ path: path.join(output, `${name}.png`) });
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await sidebar.getByRole("button", { name: "Search", exact: true }).click();
  await page.locator('[data-feature="launcher"]').getByRole("button", { name: "Goblin", exact: true }).click();
  await tile.waitFor();
  await expect(squares).toHaveCount(20);
  await expect(tile.getByRole("heading", { name: "Crew", exact: true })).toBeVisible();
  await expect(tile).toContainText("20 goblins");
  await expect(page.locator('[data-feature="launcher"]')).toHaveCount(0);

  const labels = await squares.evaluateAll((elements) => elements.map((element) => element.getAttribute("aria-label")));
  assert.deepEqual(
    labels.map((label) => label.split(", ").slice(0, 2).join(", ")),
    crew.map((member) => `${member.quest}, ${member.name}`),
    "every goblin is a square, oldest first",
  );
  for (const index of WAITING_CREW) await expect(square(index)).toHaveAccessibleName(/, waiting/);
  await expect(square(6)).toHaveAccessibleName(/, done$/);
  await expect(square(0)).toHaveAccessibleName(/, working, Running cargo test login$/);
  await expect(square(0)).toContainText("Running cargo test login");
  await expect(square(3)).not.toContainText("Running");
  await expect(square(6)).not.toContainText("Running");
  await expect(square(0).getByRole("img", { name: "working", exact: true })).toBeVisible();
  await expect(square(3).getByRole("img", { name: "waiting", exact: true })).toBeVisible();

  await expect(square(7).getByRole("img", { name: crew[7].quest, exact: true })).toBeVisible();
  assert.equal(await square(7).locator("img[src^='blob:']").getAttribute("draggable"), "false", "a square's picture cannot be dragged");
  await expect(square(0)).toContainText("What a session refresh is");
  await expect(square(4)).toContainText(RETRY_EXPLAIN.title);
  await expect(square(6).getByRole("img", { name: "1 of 5 steps done", exact: true })).toBeVisible();
  await expect(square(13).getByRole("img", { name: "2 of 5 steps done", exact: true })).toBeVisible();
  for (const index of [1, 5]) await expect(square(index).getByText("Review", { exact: true })).toHaveCount(1);
  for (const index of [2, 3]) {
    await expect(square(index).locator("img[src^='blob:']"), "a goblin whose latest show is a widget or none wears its portrait").toHaveCount(0);
    await expect(square(index).locator("picture img")).toHaveCount(1);
  }

  const frames = await squares.evaluateAll((elements) => elements.map((element) => Math.round(element.firstElementChild.getBoundingClientRect().width)));
  assert.equal(new Set(frames).size, 1, `every square's picture or portrait sits in the same frame: ${frames.join(" ")}`);
  const columns = crewColumns(await gridWidth(), SQUARE, GAP, false);
  const placed = await boxes();
  const rows = rowLengths(placed);
  assert.equal(rows[0], columns, `a tile ${await gridWidth()}px wide holds ${columns} squares a row`);
  assert.ok(rows.slice(0, -1).every((length) => length === columns), "squares fill rows");

  fixture.chats.find((chat) => chat.id === crew[1].chatId).turns[0].state = "completed";
  fixture.tasks.find((task) => task.id === crew[1].questId).state = "ready";
  fixture.chats.push({ id: "crew-new", name: "Yarrow", title: "Release notes", kind: "codex", cwd: "/projects/atlas", model: null, created_at_ms: 500, updated_at_ms: Date.now(), turns: [{ id: "crew-new-turn", session_id: "s", state: "running", text: "", created_at_ms: 500, updated_at_ms: 500 }], takeovers: [] });
  await expect(squares).toHaveCount(21);
  await expect(square(1)).toHaveAccessibleName(/, done$/);
  const moved = await boxes();
  const where = (placedBoxes) => placedBoxes.map(({ label, x, y }) => ({ goblin: label.split(", ").slice(0, 2).join(", "), x, y }));
  assert.deepEqual(where(moved.slice(0, 20)), where(placed), "no square moves when a goblin finishes or another joins");
  assert.match(moved[20].label, /^Release notes, Yarrow/, "a goblin who joins takes the next square");

  const swapsBefore = await page.locator("[data-tile-id]").count();
  const first = await square(2).boundingBox();
  await page.mouse.move(first.x + first.width / 2, first.y + first.height / 2);
  await page.mouse.down();
  await page.mouse.move(first.x + first.width * 2, first.y + first.height / 2, { steps: 8 });
  await expect(page.locator('[data-feature="tile-swap"]')).toHaveCount(0);
  await page.mouse.up();
  assert.deepEqual(await boxes(), moved, "a square cannot be dragged");
  assert.equal(await page.locator("[data-tile-id]").count(), swapsBefore);
  const opened = page.locator('[data-feature="goblin"]');
  await expect(opened).toHaveCount(0);

  await square(0).focus();
  assert.equal(await grid.locator('[data-square][tabindex="0"]').count(), 1, "one square is the tab stop");
  await page.keyboard.press("ArrowRight");
  await expect(square(1)).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(square(1 + columns)).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(square(columns)).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(square(0)).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(square(0)).toBeFocused();
  await page.keyboard.press("End");
  await expect(square(20)).toBeFocused();
  await page.keyboard.press("Home");
  await expect(square(0)).toBeFocused();
  await expect(square(0)).toHaveAttribute("tabindex", "0");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expect(opened.getByRole("heading", { name: crew[1].quest, exact: true })).toBeVisible();
  await expect(tile).toBeVisible();

  for (const index of [2, 4, 5, 7, 8, 10]) {
    await square(index).click();
    await expect(opened.getByRole("heading", { name: crew[index].quest, exact: true })).toBeVisible();
    assert.ok((await page.locator("[data-tile-id]").count()) <= 6, "the limit of six tiles stays");
  }
  await expect(tile).toBeVisible();
  const goblinTiles = page.locator('[data-feature="goblin"]');
  while ((await goblinTiles.count()) > 0) await goblinTiles.first().getByRole("button", { name: "Close tile", exact: true }).click();

  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await checkDesign(`crew ${theme} desktop`);
    await picture(`crew-${theme}-desktop`);
  }
  await setTheme("night");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect
    .poll(() => grid.locator("picture img").evaluateAll((images) => images.filter((image) => !image.currentSrc.endsWith(".png")).length), { message: "with reduced motion every goblin rests" })
    .toBe(0);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await expect.poll(() => grid.locator("picture img").evaluateAll((images) => images.filter((image) => image.currentSrc.endsWith(".webp")).length)).toBeGreaterThan(0);

  await sidebar.getByRole("button", { name: "Search", exact: true }).click();
  await page.locator('[data-feature="launcher"]').getByRole("button", { name: "Goblin", exact: true }).click();
  await expect(page.locator('[data-feature="launcher"]')).toHaveCount(0);
  await page.setViewportSize(PHONE);
  await expect(sidebar).toHaveCount(0);
  await expect(tile).toBeVisible();
  await expect(squares).toHaveCount(21);
  assert.ok(rowLengths(await boxes()).every((length, index, all) => length === 2 || (index === all.length - 1 && length === 1)), "a phone shows two squares a row");
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await checkDesign(`crew ${theme} phone`);
    await picture(`crew-${theme}-phone`);
  }
  await setTheme("night");
  await square(4).click();
  await expect(page.locator("header").getByText(crew[4].quest, { exact: true })).toBeVisible();
  await expect(page.locator('[data-feature="goblin"]')).toBeVisible();

  assert.deepEqual(fixture.requests, [], "the Crew tile reads and never writes");

  await page.close();
  for (const viewport of [DESKTOP, PHONE]) {
    for (const theme of ["night", "light"]) {
      const fewReads = await checkSessions(FEW, viewport, theme);
      const manyReads = await checkSessions(20, viewport, theme);
      for (const [count, counted] of [[FEW, fewReads], [20, manyReads]]) {
        const label = `${count} goblins, ${theme}, ${viewport.width}px`;
        assert.ok(counted.chats >= POLLS && counted.chats <= counted.mostPolls, `${label}: the crew is read once a poll, at most ${counted.mostPolls} times, not ${counted.chats}`);
        assert.ok(Math.abs(counted.shows - counted.chats) <= 1, `${label}: shows are read in the same poll as the crew, ${counted.shows} against ${counted.chats}`);
        assert.deepEqual(counted.oneGoblin, [], `${label}: no goblin is read on its own`);
        assert.equal(new Set(counted.pictures).size, counted.pictures.length, `${label}: a square's picture is read once, not once a poll`);
      }
      assert.ok(Math.abs(manyReads.chats - fewReads.chats) <= 1, "twenty goblins read the crew as often as five");
      assert.ok(Math.abs(manyReads.shows - fewReads.shows) <= 1, "twenty goblins read shows as often as five");
    }
  }
  assert.deepEqual(errors, []);
  console.log(
    "Crew browser check passed against the fixture controller: the launcher's goblin tool opens one tile with twenty goblins as squares, fed by one poll whose reads of the crew and its shows do not grow from five goblins to twenty and never read one goblin on its own, oldest first, each with its latest picture, progress meter or explanation title, else its portrait, quest, name, state mark and reported step, rows filled to the tile's width and two a row on a phone, no square moving when one finishes or another joins, no dragging, arrow keys, Home, End and Enter, a square opening its goblin, the six tile limit kept, reduced motion, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output && !page.isClosed()) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "crew-failure.png") });
  }
  throw error;
} finally {
  await browser.close();
}
