import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addShowsWork, CEO_LINES, RETRY_EXPLAIN, showRecord, WAITING_CREW } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const OWNER_WORDS = ["Start the workshop.", "Fix the login timeout and the checkout retry, and show me how they look.", "How is the export speed going?", "Show me how the checkout retry fits together."];
const LAST_REPLY = "Rollo drew it and explained why the retry table matters.";
const SVG = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><script>alert(1)</script></svg>');

const fixture = createFixtureController();
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const { ceo, crew, records, pictures } = addShowsWork(fixture);
const inChat = records.filter((record) => record.in_chat);
const [pip, , fern] = crew;
const SHOW_IN_TILE = (tile, caption) => tile.getByRole("article", { name: new RegExp(`: ${caption}$`) });

const errors = [];
const pictureReads = [];
const showsReads = [];
const outsideReads = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const openPage = async () => {
  const context = await browser.newContext({ viewport: DESKTOP, serviceWorkers: "block" });
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin });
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
const settle = async (on) => {
  await on.waitForFunction(() => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim())));
  await on.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await on.waitForFunction(() => [...document.images].every((image) => image.complete));
};

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function streamEntries() {
  return [...document.querySelectorAll('[data-feature="ceo"] [data-feature="show"]')].map((entry) => entry.getAttribute("aria-label"));
}

const page = await openPage();
const chat = page.locator('[data-feature="ceo"]');
const shows = chat.locator('[data-feature="show"]');
const showOf = (caption) => chat.getByRole("article", { name: new RegExp(`: ${caption.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`) });

const checkDesign = async (label) => {
  await page.mouse.move(0, 0);
  await settle(page);
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  assert.deepEqual(await page.evaluate(outsideViewport), [], `${label}: every control is on screen`);
};

const review = async (name, beforePicture = async () => {}, shown = chat) => {
  for (const theme of ["night", "light"]) {
    await setTheme(page, theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(page.getByRole("complementary", { name: "Crew" })).toHaveCount(label === "phone" ? 0 : 1);
      await shown.waitFor();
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
  await expect(page.getByRole("complementary", { name: "Crew" })).toHaveCount(1);
};

try {
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await chat.getByText(LAST_REPLY, { exact: true }).waitFor();
  await expect(showOf("Why I kept the retry table on disk")).toBeVisible();

  const ownerLine = (words) => chat.locator("p").filter({ has: page.locator("span.text-working") }).filter({ hasText: words });
  for (const words of OWNER_WORDS) await expect(ownerLine(words), `${words} is the owner's and shown once`).toHaveCount(1);
  await expect(chat.locator("p").filter({ has: page.locator("span.text-working") })).toHaveCount(OWNER_WORDS.length);
  await expect(chat.getByText(/Goblins wake notice/)).toHaveCount(0);
  await expect(chat.getByText("Wake report", { exact: true })).toHaveCount(3);
  assert.equal(await shows.filter({ hasText: /^>/ }).count(), 0, "no show reads as the owner's words");
  await expect(chat.getByRole("button", { name: /^Command Center/ })).toHaveCount(0);
  await expect(chat.getByText(`${WAITING_CREW.length} cards wait in the Command Center`, { exact: true }), "the waiting cards are one quiet line with their count").toHaveCount(1);
  await expect(chat.getByText("Waits in the Command Center", { exact: true })).toHaveCount(0);
  await expect(chat.getByText(/^Run cargo test /)).toHaveCount(0);

  assert.equal(inChat.length, 5, "of many shows from twenty goblins, the engine lets five into the chat");
  assert.deepEqual(
    await page.evaluate(streamEntries),
    [
      "Rollo: The retry banner replaces the 502 on checkout",
      "Moss: Kept the sessions table and added one column instead of a new table",
      "Fern: The suite now runs in 12 seconds",
      "Rollo: How a failed charge now reaches support",
      "Rollo: Why I kept the retry table on disk",
    ],
    "the chat draws only the shows the engine let in, in its order, and folds none",
  );
  await expect(chat.getByRole("button", { expanded: false })).toHaveCount(0);
  for (const record of records.filter((shown) => !shown.in_chat)) await expect(showOf(record.caption ?? record.progress.happened), `${record.kind} stays out of the chat`).toHaveCount(0);
  await expect(chat.getByRole("img", { name: /steps done$/ })).toHaveCount(0);

  for (const record of inChat) {
    const line = showOf(record.caption).getByText(record.line, { exact: true });
    await expect(line, "the CEO says why a show matters, in the CEO's own words").toBeVisible();
    assert.equal(await line.evaluate((element) => getComputedStyle(element).color), await chat.getByText(LAST_REPLY, { exact: true }).evaluate((element) => getComputedStyle(element).color), "the CEO's line is drawn as the CEO speaking");
  }

  const box = (locator) => locator.boundingBox();
  const placed = [
    await box(ownerLine(OWNER_WORDS[1])),
    await box(showOf("The retry banner replaces the 502 on checkout")),
    await box(chat.getByText("Wake report", { exact: true }).first()),
    await box(showOf("Kept the sessions table and added one column instead of a new table")),
    await box(ownerLine(OWNER_WORDS[2])),
    await box(showOf("The suite now runs in 12 seconds")),
    await box(ownerLine(OWNER_WORDS[3])),
    await box(showOf("How a failed charge now reaches support")),
  ];
  const tops = placed.map((entry) => entry.y);
  assert.deepEqual(tops, [...tops].sort((a, b) => a - b), "each show sits after the turn that was newest when it arrived");

  const pair = showOf("The retry banner replaces the 502 on checkout");
  await expect(pair).not.toBeInViewport();
  assert.equal(pictureReads.length, 0, "a picture is not read before it comes into view");
  await expect(pair.locator("[data-picture-field]"), "a picture that is not being read shows no field").toHaveCount(0);
  let releaseBefore;
  const beforeHeld = new Promise((resolve) => {
    releaseBefore = resolve;
  });
  const beforeRoute = `${origin}/v2/shows/pictures/${pictures.before.sha256}`;
  await page.route(beforeRoute, async (route) => {
    await beforeHeld;
    await route.fallback();
  });
  await pair.scrollIntoViewIfNeeded();
  const beforeFrame = pair.getByRole("button", { name: "Open Before" });
  const field = beforeFrame.locator("[data-picture-field]");
  await expect(field, "the reserved box shows a still field of characters while its bytes are on their way").toBeVisible();
  const fieldBox = await box(field);
  releaseBefore();
  await expect(field, "the field leaves once the picture has arrived").toHaveCount(0);
  const arrived = beforeFrame.getByRole("img");
  const pictureBox = await box(arrived);
  assert.deepEqual([pictureBox.width, pictureBox.height], [fieldBox.width, fieldBox.height], "the picture takes exactly the box the field held");
  assert.deepEqual(await arrived.evaluate((image) => [getComputedStyle(image).animationName, getComputedStyle(image).animationDuration]), ["picture-arrive", "0.18s"], "the picture replaces the field with one 180ms fade");
  await page.emulateMedia({ reducedMotion: "reduce" });
  assert.equal(await arrived.evaluate((image) => getComputedStyle(image).animationName), "none", "with reduced motion the picture replaces the field without a fade");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.unroute(beforeRoute);
  await expect(pair.getByRole("img", { name: "The retry banner replaces the 502 on checkout" })).toHaveCount(2);
  await expect(pair.getByRole("img").first()).toBeVisible();
  assert.equal(pictureReads.length, 2, "each picture shown is read once, a JPEG among them");

  await expect(pair.getByText("Before", { exact: true })).toBeVisible();
  await expect(pair.getByText("After", { exact: true })).toBeVisible();
  const [beforeBox, afterBox] = [await box(pair.getByRole("button", { name: "Open Before" })), await box(pair.getByRole("button", { name: "Open After" }))];
  assert.ok(Math.abs(beforeBox.y - afterBox.y) < 1 && afterBox.x > beforeBox.x, "a before and after stand side by side at desktop width");
  await expect(showOf("How a failed charge now reaches support").getByRole("img", { name: /^Checkout retry, Cart to Charge/ })).toBeVisible();
  await expect(showOf("The suite now runs in 12 seconds").getByRole("img", { name: "Suite time, s" })).toBeVisible();
  await expect(showOf("Kept the sessions table and added one column instead of a new table")).toContainText("Moss");
  await expect(pair).toContainText("Checkout retry");
  await expect(page.locator('[data-feature="show"] .pip')).toHaveCount(0);

  const teaching = showOf("Why I kept the retry table on disk");
  await expect(teaching.getByRole("heading", { name: RETRY_EXPLAIN.title, exact: true })).toBeVisible();
  await expect(teaching).toContainText("A retry table is a list the app keeps");
  await expect(teaching.getByRole("img", { name: /^Retry table, Failed charge to Retry table on disk/ })).toBeVisible();

  const nodeFill = () => showOf("How a failed charge now reaches support").locator("rect").first().evaluate((rect) => getComputedStyle(rect).fill);
  const nightFill = await nodeFill();
  await setTheme(page, "light");
  assert.notEqual(await nodeFill(), nightFill, "a diagram the app draws follows the theme");
  await setTheme(page, "night");
  const mat = await pair.getByRole("button", { name: "Open Before" }).evaluate((frame) => ({ padding: getComputedStyle(frame).paddingTop, shadow: getComputedStyle(frame).boxShadow }));
  assert.ok(parseFloat(mat.padding) > 0 && mat.shadow !== "none", "a goblin's picture keeps its colors on a mat with a quiet edge");

  const composer = chat.getByRole("textbox");
  const postsBefore = fixture.requests.length;
  await teaching.getByRole("button", { name: "Explain this", exact: true }).click();
  await expect(composer).toHaveValue(`Explain in plain words what Rollo showed on Checkout retry: ${RETRY_EXPLAIN.title}`);
  await expect(composer).toBeFocused();
  assert.equal(fixture.requests.length, postsBefore, "asking about a show sends nothing until the owner sends");
  await composer.fill("");

  await review("shows-chat", async () => {
    if (page.viewportSize().width === PHONE.width) {
      const [phoneBefore, phoneAfter] = [await box(pair.getByRole("button", { name: "Open Before" })), await box(pair.getByRole("button", { name: "Open After" }))];
      assert.ok(phoneAfter.y > phoneBefore.y + phoneBefore.height - 1, "a before and after stack at phone width");
    }
    await teaching.scrollIntoViewIfNeeded();
  });
  await review("shows-early", () => pair.scrollIntoViewIfNeeded());
  assert.ok(pictureReads.every((read) => [pictures.login, pictures.before, pictures.after].some((picture) => picture.sha256 === read.digest)));


  await showOf("Kept the sessions table and added one column instead of a new table").getByRole("button", { name: "Open Moss" }).click();
  const mossTile = page.getByRole("region", { name: "Session cleanup", exact: true });
  await expect(SHOW_IN_TILE(mossTile, "Unit tests passed").getByRole("img", { name: "3 of 5 steps done", exact: true })).toBeVisible();
  await expect(SHOW_IN_TILE(mossTile, "Unit tests passed")).toContainText("Review by Moss");
  await expect(SHOW_IN_TILE(mossTile, "Unit tests passed").locator("p.text-sm")).toHaveCount(0);
  await expect(SHOW_IN_TILE(mossTile, "Kept the sessions table and added one column instead of a new table")).toContainText(CEO_LINES.route);
  await mossTile.getByRole("button", { name: "Close tile", exact: true }).click();

  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^Login timeout fix/ }).click();
  const pipTile = page.getByRole("region", { name: "Login timeout fix", exact: true });
  await expect(SHOW_IN_TILE(pipTile, "The sign-in page with the new error state").getByRole("img", { name: "The sign-in page with the new error state" })).toBeVisible();
  await expect(SHOW_IN_TILE(pipTile, "So the login bug makes sense").getByRole("heading", { name: "What a session refresh is", exact: true })).toBeVisible();
  await expect(SHOW_IN_TILE(pipTile, "The sign-in page with the new error state").getByText("Look at this, Overlord.", { exact: true }), "a show the CEO did not present carries no CEO words").toHaveCount(0);
  await review("shows-goblin-tile", () => page.locator('[data-feature="goblin"] [data-feature="show"]').first().scrollIntoViewIfNeeded(), page.locator('[data-feature="goblin"]'));
  await SHOW_IN_TILE(pipTile, "Refresh now starts a minute before the token expires").getByRole("button", { name: "Open src/auth/session.rs" }).click();
  await expect(page.locator('[data-feature="file-view"]').getByRole("heading", { name: "session.rs", exact: true })).toBeVisible();
  await page.locator("[data-tile-id]").filter({ has: page.locator('[data-feature="file-view"]') }).getByRole("button", { name: "Close tile", exact: true }).click();
  await pipTile.getByRole("button", { name: "Close tile", exact: true }).click();

  const second = await openPage();
  await second.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await second.locator('[data-feature="ceo"]').getByText(LAST_REPLY, { exact: true }).waitFor();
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
  const labels = await page.evaluate(streamEntries);
  const refused = ["A picture from another site", "A picture too large to draw", "A widget the schema refuses"];
  const drawn = records.filter((record) => record.in_chat && !refused.includes(record.caption)).sort((a, b) => a.seq - b.seq);
  assert.deepEqual(labels, drawn.map((record) => `${record.goblin}: ${record.caption ?? record.progress?.happened}`), "a reload draws every show once, in the engine's order, repeating none");
  assert.equal(labels.length, inChat.length + 3);

  const away = page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Away", exact: true });
  await away.click();
  await expect(away).toHaveAttribute("aria-pressed", "true");
  await expect(shows).toHaveCount(0);
  const heldSeq = next();
  records.push(showRecord(fern, heldSeq, 7200, "picture", "Held while the owner is away", { pictures: [pictures.after] }));
  await page.waitForResponse(async (response) => response.url().includes("/v2/shows?after_seq=") && (await response.json()).shows.some((record) => record.seq === heldSeq && !record.in_chat));
  fixture.away.nextReport = { ...fixture.away.nextReport, shows_withheld: 1 };
  await away.click();
  const report = page.getByRole("dialog", { name: "While you were away", exact: true });
  await expect(report.getByText("1 show held", { exact: true })).toBeVisible();
  await report.getByRole("button", { name: "Close", exact: true }).click();
  await expect(shows.first()).toBeVisible();
  await page.waitForResponse((response) => response.url().includes(`/v2/shows?after_seq=${heldSeq}`));
  await expect(showOf("Held while the owner is away")).toHaveCount(0);
  fixture.away.switch = { state: "unreadable", reason: "the record is damaged" };
  await expect(page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Reset Away", exact: true })).toBeVisible();
  await expect(shows).toHaveCount(0);
  fixture.away.switch = { state: "off" };
  await expect(shows.first()).toBeVisible();

  const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
  const copiedNotes = page.getByRole("status").filter({ hasText: /^Copied$/ });
  const dragFrom = async (from, to) => {
    await page.evaluate(() => document.getSelection()?.removeAllRanges());
    await page.evaluate(() => navigator.clipboard.writeText("nothing copied yet"));
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 10 });
    await page.mouse.up();
  };
  const pairShow = showOf("The retry banner replaces the 502 on checkout");
  await pairShow.scrollIntoViewIfNeeded();
  const caption = pairShow.getByText("The retry banner replaces the 502 on checkout", { exact: true });
  const captionBox = await caption.boundingBox();
  await dragFrom({ x: captionBox.x + 2, y: captionBox.y + captionBox.height / 2 }, { x: captionBox.x + captionBox.width - 2, y: captionBox.y + captionBox.height / 2 });
  await expect.poll(clipboard, { message: "a show's caption copies when selected" }).toBe("The retry banner replaces the 502 on checkout");
  await expect(copiedNotes).toHaveCount(0);
  const beforePicture = await pairShow.getByRole("button", { name: "Open Before" }).boundingBox();
  await dragFrom({ x: beforePicture.x + beforePicture.width / 2, y: beforePicture.y + beforePicture.height / 2 }, { x: captionBox.x + captionBox.width - 2, y: captionBox.y + captionBox.height / 2 });
  await expect(copiedNotes).toHaveCount(0);
  assert.equal(await clipboard(), "nothing copied yet", "a press on a show's picture copies nothing");
  const opened = page.locator('[data-feature="goblin"]');
  if ((await opened.count()) > 0) await opened.getByRole("button", { name: "Close tile", exact: true }).click();

  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Settings", exact: true }).click();
  const quiet = page.getByRole("radiogroup", { name: "Quiet shows", exact: true });
  const [quietOff, quietOn] = [quiet.getByRole("radio", { name: "Off", exact: true }), quiet.getByRole("radio", { name: "On", exact: true })];
  await expect(quietOff).toHaveAttribute("aria-checked", "true");
  await quietOn.click();
  await expect(quietOn).toHaveAttribute("aria-checked", "true");
  await expect(shows).toHaveCount(0);
  await quietOn.click();
  assert.deepEqual(fixture.requests.filter((request) => request.path === "/v2/shows/quiet").map((request) => request.body), [{ quiet: true }], "choosing what is already chosen sends nothing");
  await quietOff.click();
  await expect(quietOff).toHaveAttribute("aria-checked", "true");
  await expect(shows.first()).toBeVisible();
  await page.getByRole("region", { name: "Settings", exact: true }).getByRole("button", { name: "Close tile", exact: true }).click();


  fixture.shows = null;
  await page.reload();
  const readsBeforeUnserved = showsReads.length;
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: /^CEO/ }).click();
  await chat.getByText("I will.", { exact: true }).waitFor();
  for (const poll of [1, 2]) await page.waitForResponse((response) => new URL(response.url()).pathname === "/v2/chats", { timeout: 10_000 * poll });
  assert.equal(showsReads.length - readsBeforeUnserved, 1, "an engine that does not serve shows is asked once, not on every poll");
  await expect(shows).toHaveCount(0);
  await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByRole("radiogroup", { name: "Quiet shows", exact: true })).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    `Shows browser check passed against the fixture controller: the conversation with only the ${inChat.length} shows the engine let in, each after its turn with the CEO's own words, visuals, a decision and a teaching explanation, no folds, progress and routine changes only in the goblin's own tile, pictures loaded lazily and read once on a mat, widgets in the theme, Explain this filling the composer and sending nothing, wake turns as quiet notes, waiting cards as quiet lines, two pages in the same order, live arrival, markup, SVG, remote, oversize and invalid widgets refused or inert, a reload repeating none, Away and the quiet switch, opening the goblin and the file, an engine without shows, both themes at desktop and phone width.`,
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
