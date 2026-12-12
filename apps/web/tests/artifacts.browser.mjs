import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect, firefox, webkit } from "@playwright/test";
import { addEvidenceToQuestion, fixtureFor, VIEWPORTS, WORKSHOP_OPENED_AT } from "./feature-driver.mjs";
import { isUnservedRoute, origin, plainPng } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const ENGINES = { chromium, firefox, webkit };
const engine = process.env.GOBLINS_TEST_ENGINE ?? "chromium";
assert.ok(Object.hasOwn(ENGINES, engine), `GOBLINS_TEST_ENGINE is one of ${Object.keys(ENGINES).join(", ")}`);
const output = process.env.GOBLINS_SCREENSHOT_DIR;
const SHOW_HEIGHT = 280;
const MAT = 16;
const UNREADABLE = "Unreadable artifact";
const BASIC = "https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json";
const SVG = Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><script>window.__goblinRan = true</script></svg>');
const HUGE = plainPng(64, 64);
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const fence = (label, body) => `\`\`\`${label}\n${body}\n\`\`\``;
const jsonl = (...messages) => messages.map((message) => JSON.stringify(message)).join("\n");
const created = (surfaceId) => ({ version: "v0.9.1", createSurface: { surfaceId, catalogId: BASIC } });
const components = (surfaceId, ...parts) => ({ version: "v0.9.1", updateComponents: { surfaceId, components: parts } });
const picture = (title, path, bytes) => fence("goblin-ui", JSON.stringify({ version: 1, kind: "image", title, path, sha256: sha256(bytes) }));
const MARKUP = "<img src=x onerror=window.__goblinRan=true>";
const HOSTILE = [
  "Here is what could go wrong.",
  fence("goblin-ui", JSON.stringify({ version: 1, kind: "image", title: "A drawing that is SVG", path: "docs/logo.svg", sha256: sha256(SVG) })),
  fence("goblin-ui", JSON.stringify({ version: 1, kind: "html", title: "Page", body: "<b onclick=alert(1)>bold</b>" })),
  fence("goblin-ui", JSON.stringify({ version: 1, kind: "image", title: "A picture from another site", path: "https://example.org/shot.png", sha256: "a".repeat(64) })),
  fence("goblin-ui", "{not json"),
  fence("a2ui", jsonl(created("partial"))),
  fence("a2ui", jsonl(created("remote"), components("remote", { id: "root", component: "Image", url: "https://example.org/shot.png" }))),
  fence("a2ui", jsonl(created("markup"), components("markup", { id: "root", component: "Text", text: MARKUP }))),
].join("\n\n");
const FILE_PICTURES = [
  ["GIF in PNG", "docs/moving.png", "image/gif", Buffer.from("47494638396101000100800000000000ffffff2c00000000010001000002024401003b", "hex")],
  ["WebP in JPEG", "docs/photo.jpg", "image/webp", Buffer.from("524946461a000000574542505650384c0d0000002f00000010071011118888fe0700", "hex")],
];
const fileWidgets = FILE_PICTURES.map(([title, file, , bytes]) => picture(title, file, bytes));
const HOSTILE_PICTURES = [
  ...fileWidgets,
  picture("Served as SVG", "docs/served.png", SVG),
  picture("Too large to draw", "docs/huge.png", HUGE),
  'Inline markup <img src="https://example.org/pixel.png"> and a remote picture ![remote](https://example.org/remote.png) stay words.',
].join("\n\n");
const OUTSIDE_LINK = { type: "resource_link", uri: "file:///etc/hosts", name: "hosts" };

const fixture = fixtureFor("artifacts");
addEvidenceToQuestion(fixture);
fixture.question.prompt += "\n\n" + fileWidgets.join("\n\n");
const ceo = fixture.chats.find((chat) => chat.id === "ceo-chat");
const errors = [];
const outsideReads = [];
const browser = await ENGINES[engine].launch({ headless: true, executablePath: engine === "chromium" ? process.env.GOBLINS_TEST_CHROMIUM : undefined });
const context = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", reducedMotion: "reduce" });
const page = await context.newPage();
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
page.on("request", (request) => {
  const url = new URL(request.url());
  if (url.origin !== origin && url.protocol !== "blob:" && url.protocol !== "data:") outsideReads.push(url.href);
});
await page.addInitScript(() => {
  window.alert = () => {
    window.__goblinRan = true;
  };
});
await fixture.install(page);
const servePicture = (picturePath, bytes, headers) =>
  page.route(`${origin}/v2/projects/atlas/image?path=${encodeURIComponent(picturePath)}`, (route) => route.fulfill({ status: 200, body: bytes, headers: { "x-goblins-sha256": sha256(bytes), ...headers } }));
await servePicture("docs/served.png", SVG, { "content-type": "image/svg+xml", "x-goblins-image-width": "64", "x-goblins-image-height": "64" });
await servePicture("docs/huge.png", HUGE, { "content-type": "image/png", "x-goblins-image-width": "20000", "x-goblins-image-height": "64" });

for (const [, file, type, bytes] of FILE_PICTURES) {
  await servePicture(file, bytes, { "content-type": type, "x-goblins-image-width": "1", "x-goblins-image-height": "1" });
}
const checkWidgetTypes = async (scope) => {
  for (const [title] of FILE_PICTURES) {
    const refusal = scope.locator("p").filter({ hasText: title });
    await expect(refusal).toContainText("PNG or JPEG");
    await expect(scope.getByRole("img", { name: title })).toHaveCount(0);
  }
};

const crew = page.getByRole("complementary", { name: "Crew" });
const chat = page.locator('[data-feature="ceo"]');
const filesTile = page.locator("[data-tile-id]").filter({ has: page.locator('[data-feature="file-view"]') });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = async () => {
  await page.mouse.move(0, 0);
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await page.waitForFunction(() => [...document.images].every((image) => image.complete));
};
const outsideViewport = () =>
  [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
const review = async (name, shown, bring) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await bring();
      await shown().first().waitFor();
      await settle();
      const label = `${name} ${theme} ${width}`;
      for (const [rule, offenders] of Object.entries(await page.evaluate(inspectUi))) assert.deepEqual(offenders, [], `${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${label}: every control is on screen`);
      assert.equal(await page.evaluate(() => getComputedStyle(document.documentElement).colorScheme), theme === "light" ? "light" : "dark", `${label}: a drawn component leaves the page in the theme's color scheme`);
      assert.deepEqual(await page.evaluate(() => document.getAnimations().filter((animation) => animation instanceof CSSAnimation && animation.playState === "running").map((animation) => animation.animationName)), [], `${label}: nothing moves with reduced motion`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}-${engine}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
};
const openCeo = async () => {
  if (page.viewportSize().width === VIEWPORTS.phone.width) await page.getByRole("button", { name: "CEO, conversation", exact: true }).click();
  else await crew.getByRole("button", { name: /^CEO/ }).click();
  await chat.getByText("The full report is in the project.", { exact: true }).waitFor();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await openCeo();

  const fileRow = chat.locator('[data-feature="stream-file"]').getByRole("button", { name: /^Release report/ });
  await expect(fileRow, "the stream follows its newest line while pictures and components arrive").toBeInViewport();
  await expect(chat.getByRole("button", { name: "Latest", exact: true })).toHaveCount(0);

  const wide = chat.getByRole("img", { name: "Checkout as it looks now", exact: true });
  const tall = chat.getByRole("img", { name: "The settings page, top to bottom", exact: true });
  for (const shown of [wide, tall]) {
    await shown.scrollIntoViewIfNeeded();
    await expect(shown).toBeVisible();
    assert.match(await shown.getAttribute("src"), /^blob:/, "a picture is drawn from bytes read by digest, never from an address");
    const box = await shown.boundingBox();
    const column = await chat.boundingBox();
    assert.ok(box.height <= SHOW_HEIGHT - MAT + 1, `a picture is no taller than the bound, found ${box.height}`);
    assert.ok(box.width <= column.width, "a picture is no wider than its column");
  }
  assert.ok((await tall.boundingBox()).width < 60, "a tall picture keeps its shape inside the bound");

  await expect(chat.getByRole("img", { name: /^Checkout retry, Cart to Charge, Charge to Retry table$/ })).toBeVisible();
  const sketch = chat.locator('[data-feature="drawing"]');
  await expect(sketch).toHaveAttribute("aria-label", "Retry banner sketch");
  await expect(sketch.locator("polyline")).toHaveCount(3);
  await expect(chat.getByRole("table", { name: "Suite times", exact: true })).toBeVisible();

  const checklist = chat.getByRole("region", { name: "Release checklist", exact: true });
  await expect(checklist.getByRole("heading", { name: "Release checklist", exact: true })).toBeVisible();
  await expect(checklist.getByText("Signing waits for the release key.", { exact: true })).toBeVisible();
  await expect(chat.locator('[data-feature="component"]')).toHaveCount(2);
  await expect(chat.locator('[data-feature="component"]').getByRole("button")).toHaveCount(0);
  await expect(chat.getByText("Two ways to lay out checkout", { exact: true })).toBeVisible();

  const colors = async () => ({
    text: await checklist.getByText("Signing waits for the release key.", { exact: true }).evaluate((element) => getComputedStyle(element).color),
    stream: await chat.getByText("The full report is in the project.", { exact: true }).evaluate((element) => getComputedStyle(element).color),
    stroke: await sketch.locator("polyline").nth(1).evaluate((line) => getComputedStyle(line).stroke),
    font: await checklist.getByRole("heading").evaluate((element) => getComputedStyle(element).fontFamily),
  });
  const night = await colors();
  await setTheme("light");
  const light = await colors();
  await setTheme("night");
  assert.equal(night.text, night.stream, "a component's words are drawn in the stream's text color");
  assert.equal(light.text, light.stream, "and they follow the light theme");
  assert.notEqual(night.text, light.text);
  assert.notEqual(night.stroke, light.stroke, "a drawing follows the theme");
  assert.doesNotMatch(night.font, /Pixelify/, "a component's heading is not a pixel heading");

  await wide.scrollIntoViewIfNeeded();
  await chat.getByRole("button", { name: "Open Checkout as it looks now", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(page.locator('[data-feature="file-view"]').getByRole("img", { name: "checkout.jpg", exact: true }), "a picture opens larger in the Files tile by keyboard").toBeVisible();
  await filesTile.getByRole("button", { name: "Close tile", exact: true }).click();
  await fileRow.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator('[data-feature="file-view"]').getByRole("heading", { name: "report.md", exact: true }), "a file the goblin linked opens in the Files tile").toBeVisible();
  await filesTile.getByRole("button", { name: "Close tile", exact: true }).click();

  await review("artifacts-stream", () => chat.locator('[data-feature="component"]'), async () => {
    if (!(await chat.isVisible())) await openCeo();
    await chat.locator('[data-feature="component"]').first().scrollIntoViewIfNeeded();
  });

  const artifact = page.locator('[data-feature="artifact"]');
  const closeArtifact = () => artifact.getByRole("button", { name: "Close tile", exact: true }).click();
  for (const [kind, title, role, label] of [["chart", "Suite time", "img", "Suite time, s"], ["table", "Suite times", "table", "Suite times"]]) {
    const shown = artifact.getByRole(role, { name: label, exact: true });
    const open = chat.getByRole("button", { name: `Open ${title}`, exact: true });
    await review(`artifact-${kind}`, () => shown, async () => {
      const isPhone = page.viewportSize().width === VIEWPORTS.phone.width;
      if (await artifact.isVisible()) {
        if (isPhone) await page.getByRole("button", { name: "Back", exact: true }).click();
        else await closeArtifact();
      }
      if (!(await chat.isVisible())) await openCeo();
      await open.scrollIntoViewIfNeeded();
      if (isPhone) {
        assert.ok((await open.boundingBox()).height >= 44);
        await open.click();
        await expect(chat).toHaveCount(0);
      } else {
        await open.press("Enter");
        await expect(chat).toBeVisible();
      }
      await expect(shown).toBeInViewport();
      await expect(shown).toContainText("12 s");
      const header = isPhone ? page.locator("header") : artifact.locator("header");
      await expect(header.getByText("From CEO", { exact: true })).toBeInViewport();
      await expect(artifact.getByRole("button", { name: /^Open / })).toHaveCount(0);
      await expect(artifact).toHaveCount(1);
    });
    await closeArtifact();
  }

  await chat.getByRole("button", { name: "Open Checkout retry", exact: true }).click();
  await expect(artifact.getByRole("img", { name: /^Checkout retry, Cart to Charge/ })).toBeVisible();
  await chat.getByRole("button", { name: "Open component", exact: true }).first().click();
  await expect(artifact).toHaveCount(2);
  const panel = artifact.filter({ has: page.getByRole("region", { name: "Release checklist", exact: true }) });
  await expect(panel).toContainText("Signing waits for the release key.");
  await chat.getByRole("button", { name: "Open component", exact: true }).first().click();
  await expect(artifact).toHaveCount(2);
  await panel.getByRole("button", { name: "Close tile", exact: true }).click();
  await closeArtifact();

  await chat.getByRole("button", { name: "Open Suite time", exact: true }).click();
  await chat.getByRole("button", { name: "Open Suite times", exact: true }).click();
  await expect(artifact).toHaveCount(2);
  const layoutKey = "goblins-tiles";
  const tileIds = await artifact.evaluateAll((tiles) => tiles.map((tile) => tile.dataset.tileId));
  await expect.poll(() => JSON.parse(fixture.uiState.get(layoutKey) ?? "{}").root?.children?.map(({ tile }) => tile.id), {
    message: "the engine has acknowledged both artifact references before reload",
  }).toEqual(tileIds);
  const saved = fixture.uiVersions.get(layoutKey);
  await page.evaluate((key) => localStorage.removeItem(key), layoutKey);
  const turn = ceo.turns[0];
  const journal = fixture.turnEvents.get(turn.id);
  const later = journal.splice(1);
  turn.state = "running";
  let release;
  const held = new Promise((resolve) => { release = resolve; });
  await page.route((url) => url.pathname.endsWith("/turns/" + turn.id + "/events"), async (route) => {
    await held;
    await route.fallback();
  }, { times: 1 });
  try {
    await page.reload();
    await chat.getByText("The workshop is open.", { exact: true }).waitFor();
    await expect(chat.locator('[data-feature="working-line"]')).toBeVisible();
    const loading = artifact.getByRole("status").filter({ hasText: "Loading" });
    await expect(loading, "the first event of a running turn need not be the artifact").toHaveCount(2);
    turn.state = "completed";
    turn.updated_at_ms++;
    await expect(chat.locator('[data-feature="message-foot"]')).toBeVisible();
    await expect(loading, "a settled turn still has to deliver its remaining journal").toHaveCount(2);
  } finally {
    journal.push(...later);
    release();
  }
  const chartTile = artifact.filter({ has: page.getByRole("img", { name: "Suite time, s", exact: true }) });
  const tableTile = artifact.filter({ has: page.getByRole("table", { name: "Suite times", exact: true }) });
  await expect(chartTile).toBeVisible();
  await expect(tableTile).toBeVisible();
  await expect(artifact).toHaveCount(2);
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await settle();
    for (const tile of [chartTile, tableTile]) {
      assert.ok(await tile.evaluate((node) => node.scrollWidth <= node.clientWidth), "a narrow artifact fits its tile");
    }
    if (output) await page.screenshot({ path: path.join(output, `artifact-pair-${theme}-narrow-${engine}.png`) });
  }
  await setTheme("night");
  const restarted = fixtureFor("artifacts");
  restarted.uiState.set(layoutKey, saved.value);
  restarted.uiVersions.set(layoutKey, saved);
  const fresh = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", reducedMotion: "reduce" });
  fresh.on("pageerror", (error) => errors.push(error.message));
  await restarted.install(fresh);
  await fresh.goto(origin);
  const restored = fresh.locator('[data-feature="artifact"]');
  await expect(restored.getByRole("img", { name: "Suite time, s", exact: true })).toBeVisible();
  await expect(restored.getByRole("table", { name: "Suite times", exact: true })).toContainText("12 s");
  assert.deepEqual(await restored.evaluateAll((tiles) => tiles.map((tile) => tile.dataset.tileId)), tileIds);
  assert.equal(restarted.uiVersions.get(layoutKey), saved, "hydration does not overwrite the engine layout");
  await restored.first().getByRole("button", { name: "Close tile", exact: true }).click();
  await expect.poll(() => restarted.uiVersions.get(layoutKey)?.base, { message: "the first edit uses the restored revision" }).toBe(saved.writer + ":" + saved.sequence);

  const stale = JSON.parse(saved.value);
  stale.root.children[0].tile.content.chatId = "unknown-chat";
  stale.root.children[1].tile.content.turnId = "unknown-turn";
  const changed = { ...saved, value: JSON.stringify(stale), sequence: saved.sequence + 1 };
  restarted.uiState.set(layoutKey, changed.value);
  restarted.uiVersions.set(layoutKey, changed);
  await fresh.reload();
  await expect(restored.getByText("Artifact unavailable", { exact: true })).toHaveCount(2);
  await expect(restored.locator("table, [role=img]")).toHaveCount(0);
  assert.deepEqual(restarted.reads.filter(({ path }) => path.includes("/unknown-chat/") || path.includes("/unknown-turn/")), []);
  await fresh.context().close();

  fixture.turnEvents.set(turn.id, []);
  await page.reload();
  await expect(artifact.getByText("Artifact unavailable", { exact: true }), "an empty, drained journal has no artifact").toHaveCount(2);
  turn.state = "uncertain";
  turn.updated_at_ms++;
  await page.reload();
  await expect(artifact.getByText("Artifact unavailable", { exact: true }), "an uncertain turn can finish replaying an empty journal").toHaveCount(2);
  fixture.turnEvents.set(turn.id, journal);
  await expect(chartTile, "an uncertain turn keeps polling for later artifacts").toBeVisible({ timeout: 12_000 });
  await expect(tableTile).toBeVisible();
  turn.state = "completed";
  turn.updated_at_ms++;
  await tableTile.getByRole("button", { name: "Close tile", exact: true }).click();
  await closeArtifact();
  await openCeo();

  const askedAt = WORKSHOP_OPENED_AT + 60_000;
  const risky = { id: "owner-risky", session_id: "api-cleanup", state: "completed", text: "Show me what you refused.", created_at_ms: askedAt, updated_at_ms: askedAt };
  ceo.turns.push(risky);
  fixture.turnEvents.set(risky.id, [
    { seq: 1, turn_id: risky.id, kind: "message", text: HOSTILE, data: {}, created_at_ms: askedAt },
    { seq: 2, turn_id: risky.id, kind: "message", text: HOSTILE_PICTURES, data: {}, created_at_ms: askedAt },
    { seq: 3, turn_id: risky.id, kind: "message_content", text: null, data: { block: OUTSIDE_LINK }, created_at_ms: askedAt },
  ]);
  const refusedTurn = chat.getByText("Here is what could go wrong.", { exact: true });
  await chat.getByText("/etc/hosts", { exact: true }).scrollIntoViewIfNeeded();
  await expect(chat.getByText(UNREADABLE, { exact: true }), "an SVG, an HTML body, a remote address, an invalid widget, a partial and a remote component are each one plain line").toHaveCount(6);
  await expect(chat.locator('[data-feature="component"]'), "a component whose text is markup is still drawn by the catalog").toHaveCount(3);
  await expect(chat.locator('[data-feature="component"] img'), "and its markup never becomes a picture").toHaveCount(0);
  await expect(chat.getByText(/Inline markup\s+and a remote picture/), "markup and a remote picture in prose stay out of the page").toBeVisible();
  await checkWidgetTypes(chat);
  for (const title of ["Served as SVG", "Too large to draw"]) {
    const refused = chat.locator("p").filter({ hasText: title });
    await refused.scrollIntoViewIfNeeded();
    await expect(refused, `${title} ends as a plain line`).toContainText("does not understand");
    await expect(chat.getByRole("img", { name: title })).toHaveCount(0);
  }
  await expect(chat.getByRole("button", { name: /^hosts/ }), "a file outside the project is not offered to open").toHaveCount(0);
  await expect(chat.getByText("/etc/hosts", { exact: true })).toBeVisible();
  assert.deepEqual(
    await chat.evaluate((root) => [...root.querySelectorAll("img")].map((image) => image.getAttribute("src")).filter((source) => !/^(?:blob:|\/assets\/|data:image\/)/.test(source))),
    [],
    "every picture in the stream is the app's own art or bytes read by digest",
  );
  assert.equal(await chat.locator("script, iframe, object, embed, foreignObject").count(), 0, "nothing a goblin wrote becomes markup");
  assert.equal(await page.evaluate(() => window.__goblinRan ?? false), false, "nothing a goblin wrote runs");
  await review("artifacts-refused", () => chat.getByText(UNREADABLE, { exact: true }), () => refusedTurn.scrollIntoViewIfNeeded());

  const pipTurn = { ...turn, id: "pip-report", session_id: "pip-session", text: "Summarize the release." };
  fixture.chats.push({ ...ceo, id: "pip-chat", name: "Pip", title: "Release review", updated_at_ms: Date.now(), turns: [pipTurn] });
  const table = { version: 1, kind: "table", title: "Command Center", columns: ["Suite", "Time"], rows: [["Login", "12 s"]] };
  fixture.turnEvents.set(pipTurn.id, [{ ...journal[0], turn_id: pipTurn.id, text: fence("goblin-ui", JSON.stringify(table)) }]);
  await crew.getByRole("button", { name: /^Release review, Pip/ }).click();
  const pip = page.locator('[data-feature="goblin"]');
  await pip.getByRole("button", { name: "Open Command Center", exact: true }).click();
  await expect(artifact.getByRole("table", { name: "Command Center", exact: true })).toBeVisible();
  await expect(artifact.locator("header").getByText("From Pip", { exact: true })).toBeInViewport();
  await expect(artifact).toHaveAccessibleName("Command Center, From Pip");
  await closeArtifact();
  await pip.getByRole("button", { name: "Close tile", exact: true }).click();

  const openCard = async () => {
    if (page.viewportSize().width === VIEWPORTS.phone.width) await page.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click();
    else await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click();
  };
  await openCard();
  const card = page.locator('[data-feature="question-card"]');
  await expect(card.getByText("Which retry banner should ship?", { exact: true })).toBeVisible();
  await expect(card.locator('[data-feature="drawing"]')).toHaveAttribute("aria-label", "Retry banner sketch");
  await expect(card.getByRole("region", { name: "Release checklist", exact: true })).toBeVisible();
  await expect(card.getByText(UNREADABLE, { exact: true }), "an HTML body in a card is one plain line").toHaveCount(1);
  const cardPicture = card.getByRole("img", { name: "Checkout as it looks now", exact: true });
  await cardPicture.scrollIntoViewIfNeeded();
  await expect(cardPicture).toBeVisible();
  assert.ok((await cardPicture.boundingBox()).height <= SHOW_HEIGHT - MAT + 1, "a picture in a card is bounded the same way");
  await card.getByText(UNREADABLE, { exact: true }).scrollIntoViewIfNeeded();
  await checkWidgetTypes(card);
  await review("artifacts-card", () => card.locator('[data-feature="component"]'), async () => {
    if (!(await card.isVisible())) await openCard();
    await card.getByText(UNREADABLE, { exact: true }).scrollIntoViewIfNeeded();
  });

  assert.deepEqual(outsideReads, [], "nothing a goblin produced is read from another site");
  assert.deepEqual(errors, []);
  console.log(
    `Artifacts browser check passed in ${engine} against the fixture controller: pictures read by digest and bounded before layout that open in the Files tile by keyboard, a diagram, a chart, a table and a catalog component opened in their own tiles, two components through the Goblins catalog in the stream's text, a linked file that opens, the stream following its end, an SVG, an HTML body, a remote address, an oversize picture, an invalid widget and partial or remote components refused as plain lines, nothing fetched from another site and nothing run, the same evidence in a Command Center card, both themes at desktop and phone width with reduced motion.`,
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, `artifacts-failure-${engine}.png`) });
  }
  throw error;
} finally {
  await browser.close();
}
