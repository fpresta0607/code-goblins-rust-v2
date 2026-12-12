import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { addPictureToStream, addProjectFiles } from "./feature-driver.mjs";
import { createFixtureController, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };

const fixture = createFixtureController();
const { requests, chats } = fixture;
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.isScriptingTurns = true;
const ceoTurn = { id: "ceo-startup-v1", session_id: "api-cleanup", state: "completed", text: "Start the workshop.", created_at_ms: 1, updated_at_ms: 1 };
chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [ceoTurn], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
fixture.turnEvents.set(ceoTurn.id, [{ seq: 1, turn_id: ceoTurn.id, kind: "message", text: "The workshop is open.", data: {}, created_at_ms: 1 }]);
addProjectFiles(fixture);
addPictureToStream(fixture, ceoTurn.id);
fixture.projectFiles.get("atlas").push("docs/preview.GIF", "docs/cover.webp");

const errors = [];
const reads = [];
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
  if (/^\/v2\/projects\/[^/]+\/(file|image)$/.test(url.pathname)) reads.push(url.searchParams.get("path"));
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="files"]').first();
const opened = page.locator('[data-feature="file-view"]').first();
const row = (name) => tile.getByRole("button", { name, exact: true });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

const review = async (name, shown) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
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

const openLauncher = async () => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  return page.getByRole("region", { name: "New tile", exact: true });
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await (await openLauncher()).getByRole("button", { name: "Files", exact: true }).click();
  const projectsGroup = tile.getByRole("group", { name: "Projects", exact: true });
  await projectsGroup.getByRole("button", { name: "Atlas /projects/atlas", exact: true }).waitFor();
  await projectsGroup.getByRole("button", { name: "Studio /projects/studio", exact: true }).waitFor();
  await review("files-chooser", () => projectsGroup);

  await projectsGroup.getByRole("button", { name: /^Atlas/ }).click();
  const root = tile.getByRole("group", { name: "All files", exact: true });
  await expect(root.getByRole("button")).toHaveText(["docs4 files", "logs1 file", "src3 files", "Cargo.toml", "README.md"]);
  await expect(tile.getByText("Atlas", { exact: true }).first()).toBeVisible();
  await opened.getByText("Files open here", { exact: true }).waitFor();
  assert.deepEqual(reads.filter((path) => path !== "docs/diagram.png"), [], "listing files reads none of them, only the picture the CEO's stream draws");

  await row("README.md").click();
  await opened.getByRole("heading", { name: "README.md", exact: true }).waitFor();
  await expect(opened.getByText("3 lines", { exact: true })).toBeVisible();
  await expect(opened.locator("pre")).toHaveText("# Atlas\n\nA local project connected to Goblins.\n");
  assert.match(await opened.locator("pre").evaluate((element) => getComputedStyle(element).fontFamily), /JetBrains Mono/, "text is shown in the mono face");
  await expect(row("README.md")).toHaveAttribute("aria-current", "true");
  await review("files-text", () => opened.locator("pre"));

  await row("src 3 files").click();
  await row("auth 2 files").click();
  await tile.getByRole("group", { name: "src/auth", exact: true }).waitFor();
  await row("session.rs").click();
  await expect(opened.getByText("13 lines", { exact: true })).toBeVisible();
  await expect(opened.locator("pre")).toContainText("let refresh_at = token.expiry().saturating_sub(60);");
  await row("src Up").click();
  await row("All files Up").click();
  await root.waitFor();

  await row("docs 4 files").click();
  await row("diagram.png").click();
  const picture = opened.getByRole("img", { name: "diagram.png", exact: true });
  await picture.waitFor();
  assert.equal(await picture.evaluate((image) => image.naturalWidth), 192, "a picture is shown as a picture");
  await expect(opened.getByText("192 by 192", { exact: true })).toBeVisible();
  await review("files-picture", () => picture);

  const webp = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    return canvas.toDataURL("image/webp").split(",")[1];
  });
  for (const [name, type, bytes] of [
    ["preview.GIF", "image/gif", Buffer.from("47494638396101000100800000000000ffffff2c00000000010001000002024401003b", "hex")],
    ["cover.webp", "image/webp", Buffer.from(webp, "base64")],
  ]) {
    await page.route(`${origin}/v2/projects/atlas/image?path=${encodeURIComponent("docs/" + name)}`, (route) =>
      route.fulfill({ body: bytes, contentType: type, headers: { "x-goblins-sha256": createHash("sha256").update(bytes).digest("hex"), "x-goblins-image-width": "1", "x-goblins-image-height": "1" } }),
    );
    await row(name).click();
    const preview = opened.getByRole("img", { name, exact: true });
    await expect(preview).toBeVisible();
    await preview.evaluate((image) => image.decode());
    assert.equal(await preview.evaluate((image) => image.naturalWidth), 1);
  }

  await row("manual.pdf").click();
  await expect(opened.getByText("PDF document", { exact: true })).toBeVisible();
  await expect(opened.getByText("Not shown here", { exact: true })).toBeVisible();
  assert.ok(!reads.includes("docs/manual.pdf"), "a file that cannot be shown is named, never fetched");

  await row("All files Up").click();
  await row("logs 1 file").click();
  await row("build.log").click();
  await expect(opened.getByText("Too large to show", { exact: true })).toBeVisible();
  await expect(opened.getByRole("alert")).toHaveCount(0);

  const search = tile.getByRole("textbox", { name: "Search files", exact: true });
  await search.fill("exp");
  const matches = tile.getByRole("group", { name: "Matches", exact: true });
  await expect(matches.getByRole("button")).toHaveText(["expiry.rssrc/auth"]);
  await matches.getByRole("button", { name: /^expiry\.rs/ }).click();
  await expect(opened.getByRole("heading", { name: "expiry.rs", exact: true })).toBeVisible();
  await search.fill("zzz");
  await matches.getByText("Nothing matches", { exact: true }).waitFor();
  await search.fill("");

  await tile.getByRole("group", { name: "logs", exact: true }).waitFor();
  await search.focus();
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => document.activeElement?.textContent), "All filesUp", "the rows follow the search field in keyboard order");
  await page.keyboard.press("Enter");
  await root.waitFor();
  await search.focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await tile.getByRole("group", { name: "docs", exact: true }).waitFor();
  await row("All files Up").click();

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(row("README.md")).toHaveCSS("transition-duration", "0s");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  fixture.isOffline = true;
  const failure = tile.getByRole("alert");
  await failure.waitFor({ timeout: 20_000 });
  await expect(row("README.md")).toBeVisible();
  fixture.isOffline = false;
  await failure.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(failure).toHaveCount(0);

  fixture.isServingFiles = false;
  await tile.getByText("Files are not reported yet", { exact: true }).waitFor({ timeout: 20_000 });
  fixture.isServingFiles = true;

  const launcher = await openLauncher();
  await launcher.getByRole("textbox", { name: "Search", exact: true }).fill("session");
  const found = launcher.getByRole("button", { name: /^session\.rs/ });
  await expect(found).toHaveText("session.rsAtlassrc/auth");
  await found.click();
  await expect(page.locator('[data-feature="file-view"]').getByRole("heading", { name: "session.rs", exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "New tile", exact: true })).toHaveCount(0);

  await expect(page.locator('[data-feature="stream-picture"]').getByRole("img", { name: "Login flow", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Open Login flow", exact: true }).click();
  await expect(page.locator('[data-feature="file-view"]').getByRole("img", { name: "diagram.png", exact: true })).toBeVisible();

  assert.deepEqual(requests, [], "the Files tile reads and never writes");
  assert.deepEqual(errors, []);
  console.log(
    "Files browser check passed against the fixture controller: the project chooser, folders walked down and back up, text in the mono face with its line count, a picture shown as a picture, a PDF named and never fetched, a file past the size limit, search, keyboard order, reduced motion, a file opened from the launcher's search and from a picture in the stream, a failed read, an unserved list, nothing written, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "files-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
