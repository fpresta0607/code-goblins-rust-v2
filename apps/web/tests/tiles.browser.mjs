import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const fixture = fixtureFor("crew");
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const ceo = page.getByRole("region", { name: "CEO", exact: true });
const pip = page.getByRole("region", { name: "Login tests", exact: true });
const center = page.getByRole("region", { name: "Command Center", exact: true });
const usage = page.getByRole("region", { name: "Usage", exact: true });
const launcher = page.getByRole("region", { name: "New tile", exact: true });
const pipField = pip.getByRole("textbox", { name: "Message Pip", exact: true });
const dropMarks = page.locator("[data-feature='tile-swap']");
const PIP_LINE = "The refresh timer starts after the token has expired.";
const DRAFT = "Keep this draft";

const middle = async (locator) => {
  const box = await locator.boundingBox();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
};
const grab = async (tile) => {
  const at = await middle(tile.locator("header h2"));
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
};
const hoverOver = async (locator) => {
  const at = await middle(locator);
  await page.mouse.move(at.x, at.y, { steps: 8 });
};
const drop = async (tile, target) => {
  await grab(tile);
  await hoverOver(target);
  await page.mouse.up();
};
const placement = async (subject, anchor) => {
  const [box, against] = [await subject.boundingBox(), await anchor.boundingBox()];
  if (!box || !against) return "missing";
  if (box.x >= against.x + against.width - 1 && Math.abs(box.y - against.y) < 2) return "right";
  if (box.y >= against.y + against.height - 1 && Math.abs(box.x - against.x) < 2) return "below";
  return "elsewhere";
};
const expectPlaced = (subject, anchor, where, message) => expect.poll(() => placement(subject, anchor), { message }).toBe(where);
const holdsFocus = (tile) => tile.evaluate((node) => node.contains(document.activeElement));
const setTheme = async (theme) => {
  await page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
  await page.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {}))));
};
const footing = async (pane) => {
  const composer = pane.locator("[data-mode]");
  const [box, field, area] = [await composer.boundingBox(), await composer.locator("textarea").boundingBox(), await pane.boundingBox()];
  const bottom = area.y + area.height;
  return { height: box.height, gap: bottom - (box.y + box.height), fieldGap: bottom - (field.y + field.height), inset: box.x - area.x };
};
const expectInLine = async (first, second, label) => {
  const [one, other] = [await footing(first), await footing(second)];
  for (const measure of ["height", "gap", "fieldGap", "inset"]) {
    assert.ok(Math.abs(one[measure] - other[measure]) < 1, `${label}: the composers' ${measure} is ${one[measure]} and ${other[measure]}`);
  }
};
const tokenColor = (token) =>
  page.evaluate((name) => {
    const probe = document.createElement("span");
    probe.style.color = `var(${name})`;
    document.querySelector(".ui").append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  }, token);

try {
  await page.goto(origin);
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  await pip.getByText(PIP_LINE, { exact: true }).waitFor();
  await expect(pip.locator("header")).not.toHaveClass(/cursor-grab/);
  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  await center.getByText("Nothing needs you", { exact: true }).waitFor();
  await expectPlaced(center, pip, "right", "the Command Center opens right of Pip");
  await expect(pip).toHaveAttribute("aria-keyshortcuts", "Alt+Shift+ArrowLeft Alt+Shift+ArrowRight Alt+Shift+ArrowUp Alt+Shift+ArrowDown");

  await page.mouse.move(0, 0);
  await pipField.focus();
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await expectInLine(ceo, pip, `the CEO and Pip side by side in ${theme}`);
    for (const tile of [pip, center]) {
      const surface = await tile.evaluate((node) => ({ image: getComputedStyle(node).backgroundImage, animations: node.getAnimations().length }));
      assert.match(surface.image, /^linear-gradient/, `${theme}: a tile's surface is a gradient, never a flat fill`);
      assert.equal(surface.animations, 0, `${theme}: a tile's surface never moves`);
    }
    assert.match(await pip.locator("header").evaluate((node) => getComputedStyle(node).boxShadow), new RegExp(`^${(await tokenColor("--color-focus")).replace(/[()]/g, "\\$&")}`), `${theme}: the tile that has focus is marked`);
    assert.equal(await center.locator("header").evaluate((node) => getComputedStyle(node).boxShadow), "none", `${theme}: a tile without focus is not marked`);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `composers-in-line-${theme}.png`) });
    }
  }
  await setTheme("night");
  await pipField.fill("First line\nSecond line\nThird line");
  const [ceoFooting, grownFooting] = [await footing(ceo), await footing(pip)];
  assert.ok(grownFooting.height > ceoFooting.height + 20, "a draft of three lines grows its composer");
  assert.ok(Math.abs(grownFooting.gap - ceoFooting.gap) < 1, "a grown composer grows upward and its bottom stays in line with the CEO's");
  await pipField.fill("");

  await pipField.fill(DRAFT);
  const requestsBefore = fixture.requests.length;
  await grab(center);
  await hoverOver(pip);
  await expect(pip.locator("[data-feature='tile-swap']")).toBeVisible();
  await expect(dropMarks).toHaveCount(1);
  await expect(pipField).toBeFocused();
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    const mark = await pip.locator("[data-feature='tile-swap']").evaluate((node) => ({ color: getComputedStyle(node).outlineColor, style: getComputedStyle(node).outlineStyle, animations: node.getAnimations().length }));
    assert.deepEqual(mark, { color: await tokenColor("--color-focus"), style: "solid", animations: 0 }, `${theme}: the drop feedback is the focus token, drawn without motion`);
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `swap feedback ${theme}: ${rule}`);
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `tile-swap-${theme}-desktop.png`) });
    }
  }
  await setTheme("night");
  await hoverOver(center);
  await expect(dropMarks).toHaveCount(0);
  await hoverOver(pip);
  await expect(dropMarks).toHaveCount(1);
  await page.mouse.up();
  await expectPlaced(pip, center, "right", "dropping the Command Center on Pip swaps their places");
  await expect(dropMarks).toHaveCount(0);
  await pip.getByText(PIP_LINE, { exact: true }).waitFor();
  await expect(pipField).toHaveValue(DRAFT);
  await expect(pipField).toBeFocused();
  await center.getByText("Nothing needs you", { exact: true }).waitFor();
  assert.equal(fixture.requests.length, requestsBefore, "a swap is a view preference, not a request");

  await drop(pip, pip.locator("header h2"));
  await expectPlaced(pip, center, "right", "a tile dropped on itself stays where it was");
  await drop(center, ceo);
  await expectPlaced(pip, center, "right", "a tile dropped on the CEO stays where it was");
  await grab(center);
  await hoverOver(pip);
  await expect(dropMarks).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(dropMarks).toHaveCount(0);
  await page.mouse.up();
  await expectPlaced(pip, center, "right", "Escape cancels a drag");
  assert.equal(fixture.requests.filter((request) => request.path.endsWith("/cancel")).length, 0, "Escape during a drag stops no goblin");
  await center.locator("header h2").click();
  await expectPlaced(pip, center, "right", "a click on a title moves nothing");

  const centerMaximize = center.getByRole("button", { name: "Maximize", exact: true });
  await centerMaximize.focus();
  await page.keyboard.press("Alt+Shift+ArrowRight");
  await expectPlaced(center, pip, "right", "Alt Shift Right swaps a tile with the one to its right");
  await expect(centerMaximize).toBeFocused();
  await page.keyboard.press("Alt+Shift+ArrowRight");
  await expectPlaced(center, pip, "right", "nothing lies past the right edge");
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  await expectPlaced(pip, center, "right", "Alt Shift Left swaps it back");
  await expect(centerMaximize).toBeFocused();
  await pipField.focus();
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  await expectPlaced(pip, center, "right", "the swap keys do nothing while typing");

  await center.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Place below", exact: true }).click();
  await launcher.getByRole("button", { name: "Usage", exact: true }).click();
  await usage.waitFor();
  await expectPlaced(usage, center, "below", "Usage opens below the Command Center");
  await expectPlaced(pip, center, "right", "Pip stays right of the Command Center");
  await pipField.focus();
  await drop(pip, center);
  await expectPlaced(center, pip, "right", "Pip takes the Command Center's place in its column");
  await expectPlaced(usage, pip, "below", "Usage stays below the place Pip took");
  await expectInLine(ceo, pip, "the CEO and Pip at the top of a column");
  await pip.getByText(PIP_LINE, { exact: true }).waitFor();
  await expect(pipField).toHaveValue(DRAFT);
  await expect(pipField).toBeFocused();
  const usageMaximize = usage.getByRole("button", { name: "Maximize", exact: true });
  await usageMaximize.focus();
  await page.keyboard.press("Alt+Shift+ArrowUp");
  await expectPlaced(pip, usage, "below", "Alt Shift Up swaps Usage with the tile above it");
  await expect(usageMaximize).toBeFocused();
  await page.keyboard.press("Alt+Shift+ArrowRight");
  await expectPlaced(usage, center, "right", "Alt Shift Right moves Usage across into the Command Center's place");
  await expectPlaced(pip, center, "below", "the Command Center takes Usage's place above Pip");
  assert.ok(await holdsFocus(usage), "focus moves with the tile it was in");
  await expect(usageMaximize).toBeFocused();

  await usageMaximize.click();
  await expect(center).toBeHidden();
  await expect(usage, "a maximized tile offers Escape back, and no swap keys").toHaveAttribute("aria-keyshortcuts", "Escape");
  await expect(usage.locator("header")).not.toHaveClass(/cursor-grab/);
  const usageBox = await usage.boundingBox();
  await usage.getByRole("button", { name: "Restore", exact: true }).focus();
  await page.keyboard.press("Alt+Shift+ArrowLeft");
  assert.deepEqual(await usage.boundingBox(), usageBox, "a maximized tile has nothing beside it to swap with");
  await usage.getByRole("button", { name: "Restore", exact: true }).click();
  await center.waitFor();
  await expect(ceo).toBeVisible();

  await usageMaximize.click();
  await expect(ceo, "a maximized tile takes the CEO's column as well").toBeHidden();
  const crewRight = (await crew.boundingBox()).x + (await crew.boundingBox()).width;
  const fullBox = await usage.boundingBox();
  assert.ok(Math.abs(fullBox.x - crewRight) <= 2 && Math.abs(fullBox.x + fullBox.width - VIEWPORTS.desktop.width) <= 2, "a maximized tile spans from the sidebar to the window edge");
  await usage.getByRole("button", { name: "Restore", exact: true }).focus();
  await page.keyboard.press("Escape");
  await center.waitFor();
  await expect(ceo, "Escape returns the tile to its place beside the CEO").toBeVisible();

  const before = { pip: await pip.boundingBox(), center: await center.boundingBox(), usage: await usage.boundingBox() };
  await page.reload();
  await pip.getByText(PIP_LINE, { exact: true }).waitFor();
  await usage.waitFor();
  assert.deepEqual({ pip: await pip.boundingBox(), center: await center.boundingBox(), usage: await usage.boundingBox() }, before, "the swapped layout holds across a reload");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await grab(pip);
  await hoverOver(center);
  await expect(center.locator("[data-feature='tile-swap']")).toBeVisible();
  assert.equal(await page.evaluate(() => document.getAnimations().length), 0, "nothing moves while a tile is dragged");
  await page.mouse.up();
  await expectPlaced(center, pip, "below", "Pip and the Command Center trade places with reduced motion too");
  await page.emulateMedia({ reducedMotion: null });

  await page.setViewportSize(VIEWPORTS.phone);
  await expect(crew).toHaveCount(0);
  await expect(page.locator("[data-tile-id]")).toHaveCount(0);
  await expect(page.locator("[aria-keyshortcuts*='Alt+Shift']")).toHaveCount(0);
  await expect(dropMarks).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log("Tile browser check passed against the fixture controller: dragging a title swaps two tiles side by side and across a column, each keeps its content and focus, a drop on itself or outside and Escape move nothing, Alt Shift arrows swap from the keyboard, nothing swaps while maximized or at phone width, and the feedback holds in both themes and with reduced motion.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "tiles-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
