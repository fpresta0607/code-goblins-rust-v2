import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addShowsWork, showRecord } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const OWNER_WORDS = ["Start the workshop.", "Fix the login timeout and the checkout retry, and show me how they look.", "How is the export speed going?", "Show me how the checkout retry fits together."];
const SVG = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><script>alert(1)</script></svg>');

const fixture = createFixtureController();
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const { ceo, crew, records, pictures } = addShowsWork(fixture);
const inChat = records.filter((record) => record.in_chat);
const [pip, , fern] = crew;

const errors = [];
const pictureReads = [];
const showsReads = [];
const outsideReads = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const openPage = async () => {
  const context = await browser.newContext({ viewport: DESKTOP, serviceWorkers: "block" });
  const opened = await context.newPage();
  opened.on("pageerror", (error) => errors.push(error.message));
  opened.on("console", (message) => {
    if (message.type() !== "error") return;
    if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
    errors.push(message.text());
  });
  opened.on("request", (request) => {
    const url = new URL(request.url());
    if (url.origin !== origin) outsideReads.push(url.href);
    if (url.pathname.startsWith("/v2/shows/pictures/")) pictureReads.push({ page: opened, digest: url.pathname.split("/").at(-1) });
    if (url.pathname === "/v2/shows") showsReads.push(url.href);
  });
  await fixture.install(opened);
  await opened.goto(origin);
  await opened.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  return opened;
};

const setTheme = (on, theme) => on.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = (on) =>
  on.evaluate(async () => {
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

function streamEntries() {
  const chat = document.querySelector('[data-feature="ceo"]');
  return [...chat.querySelectorAll('[data-feature="show"], button[aria-expanded]')].map((entry) => (entry.matches('[data-feature="show"]') ? entry.getAttribute("aria-label") : entry.textContent.trim()));
}

const page = await openPage();
const chat = page.locator('[data-feature="ceo"]');
const shows = chat.locator('[data-feature="show"]');
const folds = chat.getByRole("button", { name: /^\d+ shows$/ });
const showOf = (caption) => chat.getByRole("article", { name: new RegExp(`: ${caption.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`) });

const unfoldAll = async (on) => {
  const closed = on.locator('[data-feature="ceo"]').getByRole("button", { name: /^\d+ shows$/, expanded: false });
  while ((await closed.count()) > 0) await closed.first().click();
};

const checkDesign = async (label) => {
  await page.mouse.move(0, 0);
  await settle(page);
  await page.waitForFunction(() => [...document.images].every((image) => image.complete));
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  assert.deepEqual(await page.evaluate(outsideViewport), [], `${label}: every control is on screen`);
};

const review = async (name, beforePicture = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(page, theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(page.getByRole("complementary", { name: "Crew" })).toHaveCount(label === "phone" ? 0 : 1);
      await chat.waitFor();
      await beforePicture();
      await checkDesign(`${name} ${theme} ${label}`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme(page, "night");
  await page.setViewportSize(DESKTOP);
};

try {
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await chat.getByText("Rollo drew it, and Fern sent the export dashboard.", { exact: true }).waitFor();
  await expect(showOf("The export dashboard after streaming the rows")).toBeVisible();

  const ownerLine = (words) => chat.locator("p").filter({ has: page.locator("span.text-working") }).filter({ hasText: words });
  for (const words of OWNER_WORDS) await expect(ownerLine(words), `${words} is the owner's and shown once`).toHaveCount(1);
  await expect(chat.locator("p").filter({ has: page.locator("span.text-working") })).toHaveCount(OWNER_WORDS.length);
  await expect(chat.getByText(/Goblins wake notice/)).toHaveCount(0);
  await expect(chat.getByText("Wake report", { exact: true })).toHaveCount(3);
  assert.equal(await shows.filter({ hasText: /^>/ }).count(), 0, "no show reads as the owner's words");

  assert.deepEqual(await folds.allTextContents(), ["6 shows", "13 shows", "11 shows"], "runs of more than three fold to one line with their count");
  assert.equal(await shows.count(), 2 + 3 + 3, "runs of three or fewer stay open");
  const order = await page.evaluate(streamEntries);
  assert.deepEqual(
    order.filter((entry) => !/^\d+ shows$/.test(entry)),
    ["Pip: The sign-in page with the new error state", "Moss: Kept the sessions table and added one column instead of a new table", "Rollo: The retry banner replaces the 502 on checkout", "Fern: The suite now runs in 12 seconds", "Pip: Refresh now starts a minute before the token expires", "Rollo: How a failed charge now reaches support", "Pip: The login refresh, drawn from the code", "Fern: The export dashboard after streaming the rows"],
    "shows keep the engine's order",
  );
  const box = (locator) => locator.boundingBox();
  const [ownerAsk, firstShow, wakeNote, exportAsk, pairShow] = [
    await box(ownerLine(OWNER_WORDS[1])),
    await box(showOf("The sign-in page with the new error state")),
    await box(chat.getByText("Wake report", { exact: true }).first()),
    await box(ownerLine(OWNER_WORDS[2])),
    await box(showOf("The retry banner replaces the 502 on checkout")),
  ];
  assert.ok(ownerAsk.y < firstShow.y && firstShow.y < wakeNote.y && wakeNote.y < exportAsk.y && exportAsk.y < pairShow.y, "each show sits after the turn that was newest when it arrived");

  await expect(showOf("The export dashboard after streaming the rows").getByRole("img", { name: "The export dashboard after streaming the rows" })).toBeVisible();
  const picturesAtOpen = pictureReads.length;
  assert.ok(picturesAtOpen > 0 && picturesAtOpen < 5, `pictures load as they come into view, ${picturesAtOpen} of 5 at first`);
  await showOf("The sign-in page with the new error state").scrollIntoViewIfNeeded();
  await expect(showOf("The sign-in page with the new error state").getByRole("img", { name: "The sign-in page with the new error state" })).toBeVisible();
  assert.equal(pictureReads.length, 5, "each picture shown is read once");

  const pair = showOf("The retry banner replaces the 502 on checkout");
  await expect(pair.getByText("Before", { exact: true })).toBeVisible();
  await expect(pair.getByText("After", { exact: true })).toBeVisible();
  const [beforeBox, afterBox] = [await box(pair.getByRole("button", { name: "Open Before" })), await box(pair.getByRole("button", { name: "Open After" }))];
  assert.ok(Math.abs(beforeBox.y - afterBox.y) < 1 && afterBox.x > beforeBox.x, "a before and after stand side by side at desktop width");
  await expect(showOf("The login refresh, drawn from the code").getByRole("img", { name: /^Login refresh, Browser to Session/ })).toBeVisible();
  await expect(showOf("The suite now runs in 12 seconds").getByRole("img", { name: "Suite time, s" })).toBeVisible();
  await expect(showOf("Refresh now starts a minute before the token expires").getByRole("figure", { name: "Changes to src/auth/session.rs" })).toContainText("saturating_sub(60)");
  await expect(showOf("Kept the sessions table and added one column instead of a new table")).toContainText("Moss");
  await expect(showOf("The sign-in page with the new error state")).toContainText("Look at this, Overlord.");
  await expect(showOf("The sign-in page with the new error state")).toContainText("Login timeout fix");
  await expect(page.locator('[data-feature="show"] .pip')).toHaveCount(0);

  await review("shows-chat", async () => {
    if (page.viewportSize().width === PHONE.width) {
      const [phoneBefore, phoneAfter] = [await box(pair.getByRole("button", { name: "Open Before" })), await box(pair.getByRole("button", { name: "Open After" }))];
      assert.ok(phoneAfter.y > phoneBefore.y + phoneBefore.height - 1, "a before and after stack at phone width");
    }
    await showOf("The export dashboard after streaming the rows").scrollIntoViewIfNeeded();
  });

  await folds.first().click();
  await expect(folds.first()).toHaveAttribute("aria-expanded", "true");
  assert.equal(await shows.count(), 2 + 6 + 3 + 3, "a folded run unfolds in place");
  await review("shows-unfolded", () => folds.first().scrollIntoViewIfNeeded());
  await unfoldAll(page);
  assert.equal(await shows.count(), inChat.length, "every show the engine let into the chat is drawn once");

  await page.evaluate(() => {
    window.longTasks = [];
    new PerformanceObserver((list) => window.longTasks.push(...list.getEntries().map((entry) => entry.duration))).observe({ type: "longtask", buffered: false });
  });
  const scroller = chat.locator(".overflow-auto").first();
  const height = await scroller.evaluate((element) => element.scrollHeight);
  for (let top = height; top >= 0; top -= 600) {
    await scroller.evaluate((element, value) => element.scrollTo(0, value), top);
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  }
  const longest = Math.max(0, ...(await page.evaluate(() => window.longTasks)));
  assert.ok(longest < 400, `scrolling through ${inChat.length} shows stays smooth, the longest task took ${Math.round(longest)}ms`);
  assert.ok(pictureReads.every((read) => [pictures.login, pictures.before, pictures.after, pictures.map, pictures.dashboard].some((picture) => picture.sha256 === read.digest)));

  const second = await openPage();
  await second.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await second.locator('[data-feature="ceo"]').getByText("Rollo drew it, and Fern sent the export dashboard.", { exact: true }).waitFor();
  await unfoldAll(second);
  assert.deepEqual(await second.evaluate(streamEntries), await page.evaluate(streamEntries), "two pages show the same shows in the same order");

  const liveTurn = { id: "owner-live", session_id: "api-cleanup", state: "completed", text: "Keep me posted.", created_at_ms: 7000, updated_at_ms: 7000 };
  ceo.turns.push(liveTurn);
  fixture.turnEvents.set(liveTurn.id, [{ seq: 1, turn_id: liveTurn.id, kind: "message", text: "I will.", data: {}, created_at_ms: 7000 }]);
  await second.close();
  await expect(chat.getByText("I will.", { exact: true })).toBeVisible();
  const svg = { sha256: createHash("sha256").update(SVG).digest("hex"), width: 64, height: 64 };
  await page.route(`${origin}/v2/shows/pictures/${svg.sha256}`, (route) =>
    route.fulfill({ status: 200, body: SVG, headers: { "content-type": "image/svg+xml", "x-goblins-sha256": svg.sha256, "x-goblins-image-width": "64", "x-goblins-image-height": "64" } }),
  );
  const next = () => records.length + 1;
  records.push(showRecord(fern, next(), 7100, "picture", "A new picture arrives while you watch", { pictures: [pictures.login] }));
  records.push(showRecord(pip, next(), 7110, "route", "<img src=x onerror=alert(1)> Kept the markup as text", {}));
  records.push(showRecord(pip, next(), 7120, "picture", "A drawing that is not a picture", { pictures: [svg] }));
  records.push(showRecord(pip, next(), 7130, "picture", "A picture from another site", { pictures: [{ url: "https://example.org/shot.png", width: 640, height: 400 }] }));
  records.push(showRecord(pip, next(), 7140, "picture", "A picture too large to draw", { pictures: [{ ...pictures.login, width: 20000 }] }));
  records.push(showRecord(pip, next(), 7150, "chart", "A widget the schema refuses", { widget: { version: 1, kind: "html", title: "Page", body: "<b>bold</b>" } }));
  await showOf("A new picture arrives while you watch").waitFor();
  const markup = showOf("<img src=x onerror=alert(1)> Kept the markup as text");
  await expect(markup).toContainText("<img src=x onerror=alert(1)> Kept the markup as text");
  await expect(markup.locator("img:not(picture img)")).toHaveCount(0);
  await showOf("A drawing that is not a picture").scrollIntoViewIfNeeded();
  await expect(showOf("A drawing that is not a picture").getByRole("img", { name: "A drawing that is not a picture" })).toHaveCount(0);
  await expect(showOf("A drawing that is not a picture")).toContainText("does not understand");
  for (const caption of ["A picture from another site", "A picture too large to draw", "A widget the schema refuses"]) await expect(showOf(caption)).toHaveCount(0);
  assert.deepEqual(outsideReads, [], "a show never reads from another site");

  await page.reload();
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await showOf("A new picture arrives while you watch").waitFor();
  await unfoldAll(page);
  const afterReload = await page.evaluate(streamEntries);
  const labels = afterReload.filter((entry) => !/^\d+ shows$/.test(entry));
  assert.equal(new Set(labels).size, labels.length, "a reload repeats no show");
  assert.equal(labels.length, inChat.length + 3, "a reload draws every show once");

  const away = page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Away", exact: true });
  await away.click();
  await expect(away).toHaveAttribute("aria-pressed", "true");
  await expect(shows).toHaveCount(0);
  await expect(folds).toHaveCount(0);
  await away.click();
  await expect(shows.first()).toBeVisible();
  fixture.shows.isAway = true;
  const heldSeq = next();
  records.push(showRecord(fern, heldSeq, 7200, "picture", "Held while the owner is away", { pictures: [pictures.dashboard] }));
  await page.waitForResponse(async (response) => response.url().includes("/v2/shows?after_seq=") && (await response.json()).shows.some((record) => record.seq === heldSeq));
  fixture.shows.isAway = false;
  await page.waitForResponse((response) => response.url().includes(`/v2/shows?after_seq=${heldSeq}`));
  await expect(showOf("Held while the owner is away")).toHaveCount(0);

  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Settings", exact: true }).click();
  const quiet = page.getByRole("checkbox", { name: /^Quiet shows/ });
  await expect(quiet).toHaveAttribute("aria-checked", "false");
  await quiet.click();
  await expect(quiet).toHaveAttribute("aria-checked", "true");
  await expect(shows).toHaveCount(0);
  assert.deepEqual(fixture.requests.filter((request) => request.path === "/v2/shows/quiet").map((request) => request.body), [{ quiet: true }]);
  await quiet.click();
  await expect(quiet).toHaveAttribute("aria-checked", "false");
  await expect(shows.first()).toBeVisible();

  await showOf("Refresh now starts a minute before the token expires").getByRole("button", { name: "Open src/auth/session.rs" }).click();
  await expect(page.locator('[data-feature="file-view"]').getByRole("heading", { name: "session.rs", exact: true })).toBeVisible();
  await showOf("The sign-in page with the new error state").getByRole("button", { name: "Open Pip" }).click();
  await expect(page.locator('[data-feature="goblin"]').getByRole("heading", { name: "Login timeout fix", exact: true })).toBeVisible();

  fixture.shows = null;
  await page.reload();
  const readsBeforeUnserved = showsReads.length;
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await chat.getByText("I will.", { exact: true }).waitFor();
  for (const poll of [1, 2]) await page.waitForResponse((response) => new URL(response.url()).pathname === "/v2/chats", { timeout: 10_000 * poll });
  assert.equal(showsReads.length - readsBeforeUnserved, 1, "an engine that does not serve shows is asked once, not on every poll");
  await expect(shows).toHaveCount(0);
  await expect(folds).toHaveCount(0);
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("checkbox", { name: /^Quiet shows/ })).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    `Shows browser check passed against the fixture controller: ${inChat.length} shows from twenty goblins between the CEO's messages in the engine's order, every kind drawn, runs over three folded, pictures loaded lazily and read once, smooth scrolling, wake turns as quiet notes, two pages in the same order, live arrival, markup, SVG, remote, oversize and invalid widgets refused or inert, a reload repeating none, Away and the quiet switch, opening the goblin and the file, an engine without shows, both themes at desktop and phone width.`,
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "shows-failure.png") });
  }
  throw error;
} finally {
  await browser.close();
}
