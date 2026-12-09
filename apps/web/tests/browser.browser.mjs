import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const PAGE = { width: 800, height: 500 };
const MAX_FRAME_BYTES = 512 * 1024;
const LOGIN = "http://localhost:3000/login";

const fixture = fixtureFor("browsers");
const served = fixture.browsers;
const atlas = served.get("atlas");
fixture.browsers = null;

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
const tile = page.locator('[data-feature="browser"]');
const frame = page.locator('[data-feature="browser-page"]');
const canvas = frame.locator("canvas");
const title = page.getByRole("region", { name: "Browser", exact: true }).locator("header");
const takeControl = tile.getByRole("button", { name: "Take control", exact: true });
const releaseControl = tile.getByRole("button", { name: "Release", exact: true });
const reconnect = tile.getByRole("button", { name: "Reconnect", exact: true });
const addressField = tile.getByRole("textbox", { name: "Address", exact: true });
const sent = (type) => fixture.browserMessages.filter((message) => message.type === type);
const inputs = () => fixture.browserMessages.filter((message) => message.type === "pointer" || message.type === "key");
const tickets = () => fixture.requests.filter((request) => /^\/v2\/browsers\/[^/]+\/ticket$/.test(request.path));
const lastSocket = () => fixture.browserSockets.at(-1);
const tell = (message) => lastSocket().ws.send(typeof message === "string" ? message : JSON.stringify(message));
const isPainted = () => canvas.evaluate((element) => element.getContext("2d").getImageData(element.width / 2, element.height / 2, 1, 1).data[3] === 255);
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = async () => {
  await page.waitForFunction(() => ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^Loading\b/.test(line.textContent.trim())));
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
  await page.waitForFunction(() => [...document.images].every((image) => image.complete));
};

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2, .ui canvas")]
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
      await shown.waitFor();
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

const openBrowser = async (project) => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  const launcher = page.getByRole("region", { name: "New tile", exact: true });
  await expect(launcher.getByRole("button", { name: "Browser", exact: true })).toBeEnabled();
  await launcher.getByRole("button", { name: "Browser", exact: true }).click();
  await tile.getByRole("button", { name: new RegExp(`^${project}`) }).click();
};

const closeBrowser = async () => {
  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(tile).toHaveCount(0);
};

const waitForLive = async () => {
  await expect(canvas).toBeVisible();
  await expect.poll(isPainted, { message: "the frame is painted on the canvas" }).toBe(true);
  await expect.poll(() => lastSocket().isAwaitingAck, { message: "the painted frame is acknowledged" }).toBe(false);
  assert.equal(lastSocket().isClosed, false, "the page shown is the open socket's");
};

const takeAndGrant = async () => {
  await takeControl.click();
  await expect(releaseControl).toBeVisible();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Browser", exact: true }).click();
  await tile.getByRole("button", { name: /^Atlas/ }).waitFor();
  await tile.getByRole("button", { name: /^Studio/ }).waitFor();
  assert.equal(tickets().length, 0, "choosing the tool asks for no browser");
  await review("browser-projects", tile.getByRole("button", { name: /^Atlas/ }));

  await tile.getByRole("button", { name: /^Atlas/ }).click();
  await tile.getByText("The browser is not reported yet", { exact: true }).waitFor();
  await expect(reconnect).toHaveCount(0);
  assert.equal(fixture.browserSockets.length, 0, "a browser the engine does not serve is never attached");
  await review("browser-unserved", tile.getByText("The browser is not reported yet", { exact: true }));
  await closeBrowser();

  fixture.browsers = served;
  await openBrowser("Atlas");
  await waitForLive();
  await expect(tile.getByText("Pip is driving", { exact: true })).toBeVisible();
  await expect(tile.getByText("Click", { exact: true })).toBeVisible();
  await expect(title.getByText(LOGIN, { exact: true })).toBeVisible();
  await expect(page.getByRole("img", { name: `Page ${LOGIN}, Pip is driving, Click`, exact: true })).toBeVisible();
  assert.equal(new URL(lastSocket().url).search, "", "the socket address carries no ticket or token");
  assert.ok(!lastSocket().url.includes("fixture-ticket") && !lastSocket().url.includes("browser-test-token"));
  await expect.poll(() => sent("ack").length, { message: "the painted frame is acknowledged" }).toBe(1);
  assert.equal(lastSocket().framesSent, 1);
  assert.ok(sent("ack").every((message) => message.isAwaitingAck), "an acknowledgement only ever answers a frame");
  assert.equal(fixture.sendBrowserFrame(lastSocket()), true);
  await expect.poll(() => sent("ack").length, { message: "the next frame is acknowledged once painted" }).toBe(2);
  assert.equal(lastSocket().framesSent, 2);
  assert.ok(sent("ack").every((message) => message.isAwaitingAck));
  await review("browser-watching", canvas);
  await waitForLive();

  await expect(tile.getByText("Control needs a wider screen", { exact: true })).toHaveCount(0);
  tell({ type: "page", address: "http://localhost:3000/signup" });
  await expect(title.getByText("http://localhost:3000/signup", { exact: true })).toBeVisible();
  tell({ type: "driver", who: "goblin", chat_id: "pip-chat", tool: "browser_type", refused: 0 });
  await expect(tile.getByText("Type", { exact: true })).toBeVisible();
  tell({ type: "driver", who: "nobody", chat_id: null, tool: null, refused: 0 });
  await expect(tile.getByText("Nobody is acting", { exact: true })).toBeVisible();
  tell({ type: "driver", who: "goblin", chat_id: "pip-chat", tool: "browser_click", refused: 0 });
  await expect(tile.getByText("Pip is driving", { exact: true })).toBeVisible();

  await expect(canvas).not.toHaveAttribute("tabindex");
  await canvas.click();
  await page.keyboard.type("watch");
  await page.mouse.wheel(0, 200);
  await page.evaluate(() => {
    window.escapes = [];
    window.addEventListener("keydown", (event) => event.key === "Escape" && window.escapes.push(event.defaultPrevented));
  });
  await takeControl.focus();
  await page.keyboard.press("Escape");
  assert.deepEqual(await page.evaluate(() => window.escapes), [false], "Escape is not swallowed while the owner only watches");
  assert.deepEqual(inputs(), [], "nothing reaches the page while the owner watches");

  atlas.grantsControl = false;
  await takeControl.click();
  await expect(tile.getByRole("button", { name: "Taking control", exact: true })).toBeDisabled();
  assert.equal(sent("take").length, 1, "one press asks for control once");
  await canvas.click();
  await page.keyboard.type("early");
  assert.deepEqual(inputs(), [], "nothing reaches the page before the engine names the owner as the driver");
  atlas.grantsControl = true;
  fixture.grantBrowser(lastSocket());
  await expect(tile.getByText("You are in control", { exact: true })).toBeVisible();
  await expect(tile.getByText("Goblin calls are refused", { exact: true })).toBeVisible();
  await expect(releaseControl).toHaveAttribute("aria-keyshortcuts", "F8");
  await expect(canvas).toBeFocused();
  await expect(page.getByRole("application", { name: "Page http://localhost:3000/signup, You are in control, Goblin calls are refused", exact: true })).toBeVisible();

  const box = await canvas.boundingBox();
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.click(box.x + box.width / 4, box.y + (box.height * 3) / 4, { button: "right" });
  await expect.poll(() => sent("pointer").filter((message) => message.action === "up").length).toBe(2);
  const [press, pressRight] = sent("pointer").filter((message) => message.action === "down");
  assert.ok(Math.abs(press.x - PAGE.width / 2) <= 1 && Math.abs(press.y - PAGE.height / 2) <= 1, `a click lands in page pixels: ${press.x},${press.y}`);
  assert.equal(press.button, "left");
  assert.equal(press.clicks, 1);
  assert.ok(Math.abs(pressRight.x - PAGE.width / 4) <= 1 && Math.abs(pressRight.y - (PAGE.height * 3) / 4) <= 1, `a right click lands in page pixels: ${pressRight.x},${pressRight.y}`);
  assert.equal(pressRight.button, "right");
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.wheel(0, 120);
  await expect.poll(() => sent("pointer").filter((message) => message.action === "wheel").length).toBe(1);
  assert.equal(sent("pointer").find((message) => message.action === "wheel").delta_y, Math.round((120 / box.height) * PAGE.height));
  await page.keyboard.type("hi");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Control+k");
  await expect.poll(() => sent("key").filter((message) => message.action === "down").map((message) => message.text).join("")).toBe("hi\r");
  await expect.poll(() => sent("key").some((message) => message.key === "Tab")).toBe(true);
  await expect.poll(() => sent("key").some((message) => message.key === "k" && message.modifiers === 2)).toBe(true);
  await expect(canvas, "Tab is the page's while the owner drives").toBeFocused();
  await expect(page.getByRole("region", { name: "New tile", exact: true }), "the app's own keys go to the page while the owner drives").toHaveCount(0);
  await page.keyboard.press("Control+Shift+Space");
  await expect.poll(() => sent("key").some((message) => message.code === "Space" && message.action === "down"), { message: "the dictation keys go to the page while the owner drives" }).toBe(true);
  await expect(page.locator("[data-feature='dictation']")).toHaveCount(0);
  assert.ok(inputs().every((message) => message.isOwner), "every input was sent after the grant");

  fixture.grantBrowser(lastSocket(), { refused: 2, tool: "browser_click" });
  await expect(tile.getByText("2 calls from Pip refused", { exact: true })).toBeVisible();
  await review("browser-control", tile.getByText("2 calls from Pip refused", { exact: true }), ["desktop"]);

  await addressField.fill("file:///etc/hosts");
  await tile.getByRole("button", { name: "Open", exact: true }).click();
  await expect(tile.getByText("Files do not open here", { exact: true })).toBeVisible();
  await review("browser-refused", tile.getByText("Files do not open here", { exact: true }), ["desktop"]);
  await addressField.fill("javascript:alert(1)");
  await expect(tile.getByText("Files do not open here", { exact: true })).toHaveCount(0);
  await addressField.press("Enter");
  await expect(tile.getByText("Only http and https addresses open", { exact: true })).toBeVisible();
  assert.deepEqual(sent("open"), [], "a refused address is never sent");
  await addressField.fill("http://localhost:3000/dashboard");
  await addressField.press("Enter");
  await expect.poll(() => sent("open").map((message) => message.address)).toEqual(["http://localhost:3000/dashboard"]);
  await expect(title.getByText("http://localhost:3000/dashboard", { exact: true })).toBeVisible();
  await expect(addressField).toHaveValue("");
  await addressField.fill(`${origin}/`);
  await addressField.press("Enter");
  await expect.poll(() => sent("open").length, { message: "an address the tile allows goes to the engine" }).toBe(2);
  await expect(tile.getByText("The engine's own address does not open here", { exact: true }), "the engine's refusal reads like the tile's own").toBeVisible();
  await expect(addressField, "the refused address stays in the field").toHaveValue(`${origin}/`);
  await expect(title.getByText("http://localhost:3000/dashboard", { exact: true }), "a refused address leaves the page where it was").toBeVisible();
  await review("browser-engine-refused", tile.getByText("The engine's own address does not open here", { exact: true }), ["desktop"]);
  await addressField.fill("");
  await expect(tile.getByText("The engine's own address does not open here", { exact: true })).toHaveCount(0);

  await canvas.focus();
  const keysBeforeLeaving = sent("key").length;
  await page.keyboard.press("F8");
  await expect(releaseControl, "F8 leaves the page for the tile's controls").toBeFocused();
  assert.equal(sent("key").length, keysBeforeLeaving, "the leave key never reaches the page");

  await releaseControl.click();
  await expect.poll(() => sent("release").length).toBe(1);
  await expect(tile.getByText("Nobody is acting", { exact: true })).toBeVisible();
  await expect(addressField).toHaveCount(0);
  await expect(canvas).not.toHaveAttribute("tabindex");
  const inputsAfterRelease = inputs().length;
  await canvas.click();
  await page.keyboard.type("after");
  assert.equal(inputs().length, inputsAfterRelease, "nothing reaches the page after release");

  await takeAndGrant();
  const ticketsBeforePhone = tickets().length;
  await page.setViewportSize(PHONE);
  await expect.poll(() => sent("release").length, { message: "a phone width hands control back" }).toBe(2);
  await expect(tile.getByText("Control needs a wider screen", { exact: true })).toBeVisible();
  await expect(takeControl).toHaveCount(0);
  await waitForLive();
  assert.ok(tickets().length > ticketsBeforePhone);
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
  await waitForLive();

  await takeAndGrant();
  const closingSocket = lastSocket();
  await closeBrowser();
  await expect.poll(() => sent("release").length, { message: "closing the tile hands control back" }).toBe(3);
  await expect.poll(() => closingSocket.isClosed).toBe(true);

  await openBrowser("Atlas");
  await waitForLive();
  await takeAndGrant();
  lastSocket().ws.close();
  await tile.getByText("Disconnected", { exact: true }).waitFor();
  await expect(canvas).toHaveCount(0);
  await review("browser-disconnected", tile.getByText("Disconnected", { exact: true }), ["desktop"]);
  const ticketsBeforeReconnect = tickets().length;
  await reconnect.click();
  await waitForLive();
  assert.equal(tickets().length, ticketsBeforeReconnect + 1, "reconnecting asks for one new ticket");
  await expect(takeControl, "a new socket starts by watching").toBeVisible();

  tell("not a message");
  await tile.getByText("Unexpected browser message", { exact: true }).waitFor();
  await expect.poll(() => lastSocket().isClosed, { message: "a message the tile does not understand closes the socket" }).toBe(true);
  await reconnect.click();
  await waitForLive();

  fixture.sendBrowserFrame(lastSocket(), Buffer.alloc(MAX_FRAME_BYTES + 1));
  await tile.getByText("Frame too large", { exact: true }).waitFor();
  await expect.poll(() => lastSocket().isClosed, { message: "a frame over 512 KiB closes the socket" }).toBe(true);
  await reconnect.click();
  await waitForLive();

  atlas.closeReason = "the goblin's session ended";
  tell({ type: "closed", reason: atlas.closeReason });
  await tile.getByText("Browser closed: the goblin's session ended", { exact: true }).waitFor();
  await expect(canvas).toHaveCount(0);
  await expect(title.getByText("Atlas", { exact: true }), "a closed browser names its project, not a page it no longer shows").toBeVisible();
  await review("browser-closed", tile.getByText("Browser closed: the goblin's session ended", { exact: true }));
  await closeBrowser();

  await openBrowser("Studio");
  await tile.getByText("No browser running", { exact: true }).waitFor();
  await expect(reconnect).toBeVisible();
  await review("browser-stopped", tile.getByText("No browser running", { exact: true }));

  const stored = await page.evaluate(() => Object.values(localStorage).join("\n"));
  assert.ok(!stored.includes("browser-test-token"), "the token is never stored");
  assert.ok(!stored.includes("fixture-ticket"), "a ticket is never stored");
  assert.ok(fixture.browserSockets.every((socket) => new URL(socket.url).search === ""), "no socket address carries a credential");
  assert.deepEqual(errors, []);
  console.log(
    "Browser tile check passed against the fixture controller: project choice, not served, live frames paced by acknowledgement, address and acting line following messages, no input or swallowed Escape while watching, input only after the grant in page pixels, the leave key, addresses refused by the tile and by the engine, an opened address, release on button, phone width and close, disconnect and reconnect, unexpected message, oversized frame, closed, no browser running, no credential in an address or storage, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "browser-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
