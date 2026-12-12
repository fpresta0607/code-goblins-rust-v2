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
const TITLE_ROOM_PX = 8;
const FOCUS_PASS_MS = 480;
const LINE_AT_REST = "none";
const LINE_HIDDEN = "matrix(0, 0, 0, 1, 0, 0)";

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
const wallOf = (pane) =>
  pane.evaluate((node) => {
    const isPainted = (style) => style.backgroundImage !== "none" || style.backgroundColor !== "rgba(0, 0, 0, 0)";
    const fills = [];
    for (let element = node; element.tagName !== "MAIN"; element = element.parentElement) if (isPainted(getComputedStyle(element))) fills.push(element.tagName.toLowerCase());
    const bands = [...node.children].filter((child) => isPainted(getComputedStyle(child))).map((child) => child.tagName.toLowerCase());
    const pictures = [node, ...node.querySelectorAll("*")].filter((element) => getComputedStyle(element).backgroundImage.includes("url(")).length;
    const walls = [...document.querySelectorAll('[data-feature="wall"]')];
    const [own, behind] = [node.getBoundingClientRect(), walls[0].getBoundingClientRect()];
    const isBehind = behind.left <= own.left && behind.right >= own.right && behind.top <= own.top && behind.bottom >= own.bottom;
    return { fills, bands, pictures, walls: walls.length, isBehind };
  });
const wallFacts = () =>
  page.locator('[data-feature="wall"]').evaluate((wall) => {
    const style = getComputedStyle(wall);
    const box = wall.getBoundingClientRect();
    const blurred = [...document.querySelectorAll(".ui *")].filter((element) => getComputedStyle(element).backdropFilter !== "none").length;
    return { box: [box.x, box.y, box.width, box.height], layer: style.willChange, contain: style.contain, attachment: style.backgroundAttachment, size: style.backgroundSize, animations: wall.getAnimations({ subtree: true }).length, blurred };
  });
const focusAndReadLights = (control) =>
  control.evaluate((target) => {
    target.focus();
    return [...document.querySelectorAll("[data-tile-id]")].map((tile) => {
      const line = getComputedStyle(tile, "::before");
      const passes = document
        .getAnimations()
        .filter((animation) => animation.effect?.target === tile && animation.effect.pseudoElement === "::before")
        .map((animation) => ({ property: animation.transitionProperty, duration: animation.effect.getTiming().duration, iterations: animation.effect.getTiming().iterations }));
      return { name: tile.getAttribute("aria-label"), transform: line.transform, color: line.backgroundColor, height: line.height, passes };
    });
  });
const lightOn = (lights, name) => lights.find((light) => light.name === name);
const passesEnd = () => page.evaluate(() => Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {}))));

try {
  await page.goto(origin);
  await crew.getByRole("button", { name: /^Login tests/ }).click();
  await pip.getByText(PIP_LINE, { exact: true }).waitFor();
  await expect(pip.locator("header")).not.toHaveClass(/cursor-grab/);
  await pip.getByRole("button", { name: "New tile", exact: true }).click();
  await launcher.getByRole("button", { name: "Command Center", exact: true }).click();
  await center.getByText("Decisions wait here", { exact: true }).waitFor();
  await expectPlaced(center, pip, "right", "the Command Center opens right of Pip");
  await expect(pip).toHaveAttribute("aria-keyshortcuts", "Alt+Shift+ArrowLeft Alt+Shift+ArrowRight Alt+Shift+ArrowUp Alt+Shift+ArrowDown");

  await page.mouse.move(0, 0);
  await center.getByRole("button", { name: "Maximize", exact: true }).focus();
  await passesEnd();
  const taking = await focusAndReadLights(pipField);
  assert.deepEqual(lightOn(taking, "Login tests").passes, [{ property: "transform", duration: FOCUS_PASS_MS, iterations: 1 }], "a tile that takes focus runs its light once along its top edge");
  assert.equal(lightOn(taking, "Login tests").transform, LINE_HIDDEN, "the light starts at the left edge");
  assert.deepEqual([lightOn(taking, "Command Center").transform, lightOn(taking, "Command Center").passes], [LINE_HIDDEN, []], "the tile focus left loses its line at once");
  await passesEnd();
  const moving = await focusAndReadLights(pip.getByRole("button", { name: "Maximize", exact: true }));
  assert.deepEqual(moving.flatMap((light) => light.passes), [], "moving between controls in one tile does not run the light again");
  assert.equal(lightOn(moving, "Login tests").transform, LINE_AT_REST, "the line rests while focus stays in the tile");
  await pipField.focus();
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await expectInLine(ceo, pip, `the CEO and Pip side by side in ${theme}`);
    for (const [label, pane] of [["the CEO", ceo], ["Pip", pip], ["the Command Center", center]]) {
      assert.deepEqual(await wallOf(pane), { fills: [], bands: [], pictures: 0, walls: 1, isBehind: true }, `${theme}: ${label} has no fill, band or picture of its own and shows the one wall behind it`);
    }
    const lights = await focusAndReadLights(pipField);
    assert.deepEqual(lightOn(lights, "Login tests"), { name: "Login tests", transform: LINE_AT_REST, color: await tokenColor("--color-focus"), height: "2px", passes: [] }, `${theme}: the tile with focus keeps a thin line in the focus color`);
    assert.equal(lightOn(lights, "Command Center").transform, LINE_HIDDEN, `${theme}: a tile without focus shows no line`);
    for (const tile of [pip, center]) {
      const room = await tile.evaluate((node) => node.querySelector("header h2").getBoundingClientRect().top - node.getBoundingClientRect().top);
      assert.ok(room >= TITLE_ROOM_PX, `${theme}: a tile's name has room above it, ${room}px`);
    }
    if (output) {
      await mkdir(output, { recursive: true });
      await page.screenshot({ path: path.join(output, `composers-in-line-${theme}.png`) });
    }
  }
  await setTheme("night");
  const restingWall = await wallFacts();
  assert.deepEqual(
    { ...restingWall, box: null },
    { box: null, layer: "transform", contain: "strict", attachment: "scroll", size: "cover", animations: 0, blurred: 0 },
    "the wall is its own still layer: no motion, no blur, no fixed attachment",
  );
  const divider = await middle(page.locator("[data-separator]").last());
  const pipWidth = Math.round((await pip.boundingBox()).width);
  await page.mouse.move(divider.x, divider.y);
  await page.mouse.down();
  await page.mouse.move(divider.x + 60, divider.y, { steps: 4 });
  await page.mouse.up();
  await expect.poll(async () => Math.round((await pip.boundingBox()).width), { message: "dragging the divider resizes Pip" }).toBeGreaterThan(pipWidth);
  assert.deepEqual(await wallFacts(), restingWall, "resizing a tile leaves the wall as it was");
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
  await center.getByText("Decisions wait here", { exact: true }).waitFor();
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

  const localTiles = await page.evaluate(() => localStorage.getItem("goblins-tiles"));
  assert.equal(await page.evaluate(() => localStorage.getItem("goblins-drafts")), null, "drafts are never written to browser storage");
  await expect.poll(() => fixture.uiState.get("goblins-tiles") ?? null, { message: "the engine keeps the layout" }).toBe(localTiles);
  await expect.poll(() => JSON.stringify(fixture.keptEntries("draft.")), { message: "the engine keeps the drafts, one entry for each chat" }).toContain(DRAFT);
  const nextPort = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
  nextPort.on("pageerror", (error) => errors.push(error.message));
  await nextPort.addInitScript(() => {
    const request = window.fetch;
    window.fetch = (path, options) => {
      if (path === "/v2/ui-state" && options?.keepalive && options.body.includes("Final words")) {
        sessionStorage.setItem("final-sequence", String(JSON.parse(options.body).sequence));
      }
      return request(path, options);
    };
  });
  await fixture.install(nextPort);
  await nextPort.goto(origin);
  const nextPip = nextPort.getByRole("region", { name: "Login tests", exact: true });
  await nextPip.getByText(PIP_LINE, { exact: true }).waitFor();
  await expect(nextPip.getByRole("textbox", { name: "Message Pip", exact: true }), "the draft is back on the next origin").toHaveValue(DRAFT);
  const held = Promise.withResolvers();
  const firstWrite = nextPort.waitForRequest((request) => request.method() === "PUT" && request.postDataJSON().value.includes("Held write"), { timeout: 5000 });
  await nextPort.route(origin + "/v2/ui-state", async (route) => {
    if (route.request().method() === "PUT" && route.request().postDataJSON().value.includes("Held write")) {
      await held.promise;
      await route.abort();
    } else if (route.request().method() === "PUT" && route.request().postDataJSON().value.includes("Final words")) {
      await route.fulfill({ status: 204, body: "" });
    } else await route.fallback();
  });
  const pendingField = nextPip.getByRole("textbox", { name: "Message Pip", exact: true });
  await pendingField.fill("Held write");
  await firstWrite;
  await pendingField.fill("Final words");
  try {
    await nextPort.goto("about:blank");
  } finally {
    held.resolve();
  }
  await nextPort.goto(origin);
  assert.ok(Number(await nextPort.evaluate(() => sessionStorage.getItem("final-sequence"))) > (await firstWrite).postDataJSON().sequence);
  await nextPip.getByText(PIP_LINE, { exact: true }).waitFor();
  const nextLayout = {
    pip: await nextPip.boundingBox(),
    center: await nextPort.getByRole("region", { name: "Command Center", exact: true }).boundingBox(),
    usage: await nextPort.getByRole("region", { name: "Usage", exact: true }).boundingBox(),
  };
  assert.deepEqual(nextLayout, before, "the layout is back on the next origin");
  assert.equal(await nextPort.evaluate(() => localStorage.getItem("goblins-drafts")), null, "the next origin holds no copy of the drafts either");
  await nextPort.context().close();

  const keptDrafts = JSON.stringify(fixture.keptEntries("draft."));
  for (const key of [...fixture.uiState.keys()].filter((key) => key.startsWith("draft."))) fixture.uiState.delete(key);
  const legacy = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
  legacy.on("pageerror", (error) => errors.push(error.message));
  await legacy.addInitScript((drafts) => localStorage.setItem("goblins-drafts", drafts), keptDrafts);
  await fixture.install(legacy);
  await legacy.goto(origin);
  const legacyPip = legacy.getByRole("region", { name: "Login tests", exact: true });
  await expect(legacyPip.getByRole("textbox", { name: "Message Pip", exact: true }), "a draft an older version left in browser storage is restored").toHaveValue(DRAFT);
  await expect.poll(() => JSON.stringify(fixture.keptEntries("draft.")), { message: "the engine takes the older copy" }).toBe(keptDrafts);
  await expect.poll(() => legacy.evaluate(() => localStorage.getItem("goblins-drafts")), { message: "the browser copy is removed once the engine has it" }).toBeNull();
  await legacy.context().close();
  await page.reload();
  await expect(pipField).toHaveValue(DRAFT);

  const unsaved = page.locator('[data-note="unsaved"]');
  fixture.isRefusingUiState = true;
  await pipField.fill(`${DRAFT} and more`);
  await expect(unsaved, "a draft the engine refused shows as unsaved").toBeVisible();
  fixture.isRefusingUiState = false;
  await pipField.fill(DRAFT);
  await expect(unsaved, "the notice goes once the engine has the draft").toHaveCount(0);

  const secondWindow = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
  secondWindow.on("pageerror", (error) => errors.push(error.message));
  await fixture.install(secondWindow);
  await secondWindow.goto(origin);
  const secondField = secondWindow.getByRole("region", { name: "CEO", exact: true }).getByRole("textbox", { name: "Tell the CEO", exact: true });
  await secondField.fill("From the second window");
  await pipField.fill(`${DRAFT} edited`);
  await expect
    .poll(() => fixture.keptEntries("draft.").map(([, text]) => text).sort(), { message: "two windows editing different chats keep both drafts" })
    .toEqual(["From the second window", `${DRAFT} edited`].sort());
  const competing = secondWindow.getByRole("textbox", { name: "Message Pip", exact: true });
  await competing.fill("Competing draft");
  const conflict = secondWindow.getByRole("alert", { name: "Draft conflict" });
  await expect(conflict).toContainText("Competing draft");
  await expect(conflict).toContainText(`${DRAFT} edited`);
  await conflict.getByRole("button", { name: "Keep saved" }).click();
  await expect(competing).toHaveValue(`${DRAFT} edited`);
  await secondWindow.context().close();
  await pipField.fill(DRAFT);

  await page.emulateMedia({ reducedMotion: "reduce" });
  const still = await focusAndReadLights(center.getByRole("button", { name: "Maximize", exact: true }));
  assert.equal(lightOn(still, "Command Center").transform, LINE_AT_REST, "with reduced motion the line rests at once");
  assert.deepEqual(still.flatMap((light) => light.passes), [], "with reduced motion the light makes no pass");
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
  console.log("Tile browser check passed against the fixture controller: the CEO and every tile show one still wall with no fill of their own, a tile's name has room above it, the focus light runs once and rests, dragging a title swaps two tiles side by side and across a column, each keeps its content and focus, a drop on itself or outside and Escape move nothing, Alt Shift arrows swap from the keyboard, the layout and a draft come back on a new origin from what the engine kept, nothing swaps while maximized or at phone width, and the feedback holds in both themes and with reduced motion.");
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
