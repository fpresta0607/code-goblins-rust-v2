import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { atlasBrowser, fixtureFor } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const PAGE = { width: 800, height: 500 };
const MAX_FRAME_BYTES = 512 * 1024;
const LOGIN = "http://localhost:3000/login";
const SIGNUP = "http://localhost:3000/signup";
const DASHBOARD = "http://localhost:3000/dashboard";
const UNLISTED = "http://127.0.0.1:5173/";
const SITE = "http://localhost:3000/";
const PIP_TAB = "pip-1";
const MY_TAB = "you-1";
const PIP_ROW = "Dashboard\\s*Pip";
const COPY_ROW = "Dashboard\\s*You";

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
const addressLine = page.locator('[data-feature="browser-address"]');
const tabList = page.locator('[data-feature="browser-tabs"]');
const canvas = frame.locator("canvas");
const title = page.getByRole("region", { name: "Browser", exact: true }).locator("header");
const takeControl = tile.getByRole("button", { name: "Take control", exact: true });
const releaseControl = tile.getByRole("button", { name: "Release", exact: true });
const openInMyTab = tile.getByRole("button", { name: "Open in my tab", exact: true });
const reconnect = tile.getByRole("button", { name: "Reconnect", exact: true });
const addressField = tile.getByRole("textbox", { name: "Address", exact: true });
const lineButton = (name) => addressLine.getByRole("button", { name, exact: true });
const tabButton = (count) => lineButton(count === 1 ? "1 tab" : `${count} tabs`);
const tabRow = (name) => tabList.getByRole("button", { name: new RegExp(`^${name}`) });
const sent = (type) => fixture.browserMessages.filter((message) => message.type === type);
const inputs = () => fixture.browserMessages.filter((message) => message.type === "pointer" || message.type === "key");
const navigations = () => fixture.browserMessages.filter((message) => message.type === "go" || message.type === "open");
const tickets = () => fixture.requests.filter((request) => /^\/v2\/browsers\/[^/]+\/ticket$/.test(request.path));
const lastSocket = () => fixture.browserSockets.at(-1);
const tell = (message) => lastSocket().ws.send(typeof message === "string" ? message : JSON.stringify(message));
const pageNotice = (tab, address, change = {}) => ({ type: "page", tab, address, can_back: false, can_forward: false, local: true, started_by_chat_id: "pip-chat", ...change });
const driverNotice = (who, change = {}) => ({ type: "driver", tab: PIP_TAB, who, chat_id: "pip-chat", tool: null, refused: 0, ...change });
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
const resize = async (viewport) => {
  await page.setViewportSize(viewport);
  await expect(crew, "the layout follows the new width before the page is read").toHaveCount(viewport === PHONE ? 0 : 1);
};

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2, .ui canvas")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function overPage() {
  const shown = document.querySelector("[data-feature='browser-page'] canvas");
  if (!shown || shown.getBoundingClientRect().width === 0) return [];
  const box = shown.getBoundingClientRect();
  const points = [0.1, 0.5, 0.9].flatMap((x) => [0.1, 0.5, 0.9].map((y) => [box.left + box.width * x, box.top + box.height * y]));
  return points.filter(([x, y]) => document.elementFromPoint(x, y) !== shown).map(([x, y]) => `${Math.round(x)},${Math.round(y)}`);
}

const review = async (name, shown, widths = ["desktop", "phone"], prepare = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]].filter(([width]) => widths.includes(width))) {
      await resize(viewport);
      await prepare();
      await shown.waitFor();
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${label}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${name} ${theme} ${label}: every control is on screen`);
      assert.deepEqual(await page.evaluate(overPage), [], `${name} ${theme} ${label}: nothing of the app is drawn over the page`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme("night");
  await resize(DESKTOP);
  await prepare();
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

const showTab = async (name, count = 2) => {
  if ((await tabList.count()) === 0) await tabButton(count).click();
  await tabRow(name).click();
  await expect(tabList).toHaveCount(0);
};

const showMyTab = async () => {
  if ((await addressField.inputValue()) !== UNLISTED) await showTab("Vite app");
  await expect(addressField).toHaveValue(UNLISTED);
};

const openTabList = async () => {
  if ((await tabList.count()) === 0) await tabButton(2).click();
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
  await expect(addressField, "the address shows scheme, host and port in full").toHaveValue(LOGIN);
  await expect(addressField, "a goblin's address is read only while the owner watches").not.toBeEditable();
  await expect(addressLine.getByText("Pip", { exact: true }), "a goblin's tab names its goblin").toBeVisible();
  for (const name of ["Back", "Forward", "Reload"]) await expect(lineButton(name), `${name} waits for control in a goblin's tab`).toBeDisabled();
  await expect(tabButton(2)).toHaveAttribute("aria-expanded", "false");
  await expect(title.getByText("Atlas", { exact: true }), "the title names the project, the address line the page").toBeVisible();
  await expect(page.getByRole("img", { name: `Page ${LOGIN} in Pip's tab, Pip is driving, Click`, exact: true })).toBeVisible();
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
  tell(pageNotice(PIP_TAB, SIGNUP));
  await expect(addressField).toHaveValue(SIGNUP);
  tell(driverNotice("goblin", { tool: "browser_type" }));
  await expect(tile.getByText("Type", { exact: true })).toBeVisible();
  tell(driverNotice("nobody", { chat_id: null }));
  await expect(tile.getByText("Nobody is acting", { exact: true })).toBeVisible();
  await expect(addressLine.getByText("Pip", { exact: true }), "a goblin's tab names its goblin when idle").toBeVisible();
  await review("browser-goblin-idle", addressLine.getByText("Pip", { exact: true }), ["desktop"]);
  tell(driverNotice("goblin", { tool: "browser_click" }));
  await expect(tile.getByText("Pip is driving", { exact: true })).toBeVisible();
  tell(driverNotice("goblin", { tab: MY_TAB, tool: "browser_type" }));
  await expect(tile.getByText("Click", { exact: true }), "a driver of another tab leaves the shown tab's line alone").toBeVisible();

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
  await addressField.focus();
  await page.keyboard.type("http://localhost:3000/admin");
  await page.keyboard.press("Enter");
  assert.deepEqual(inputs(), [], "nothing reaches the page while the owner watches");
  assert.deepEqual(navigations(), [], "a goblin's tab is not navigated while the owner watches");
  await expect(addressField).toHaveValue(SIGNUP);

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
  await expect(page.getByRole("application", { name: `Page ${SIGNUP} in Pip's tab, You are in control, Goblin calls are refused`, exact: true })).toBeVisible();
  await expect(addressField, "the goblin's address takes typing while the owner is in control").toBeEditable();
  await expect(lineButton("Reload")).toBeEnabled();
  await expect(addressLine.getByText("Pip", { exact: true }), "the tab still names its goblin while the owner drives it").toBeVisible();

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
  assert.ok(inputs().every((message) => message.isOwner), "every input to the goblin's tab was sent after the grant");

  fixture.grantBrowser(lastSocket(), { refused: 2, tool: "browser_click" });
  await expect(tile.getByText("2 calls from Pip refused", { exact: true })).toBeVisible();
  await review("browser-control", tile.getByText("2 calls from Pip refused", { exact: true }), ["desktop"]);

  await addressField.fill("file:///etc/hosts");
  await addressField.press("Enter");
  await expect(tile.getByText("Files do not open here", { exact: true }), "the engine's refusal is one plain line").toBeVisible();
  await expect(addressField, "the refused address stays in the field").toHaveValue("file:///etc/hosts");
  await review("browser-refused", tile.getByText("Files do not open here", { exact: true }), ["desktop"]);
  await addressField.fill("javascript:alert(1)");
  await expect(tile.getByText("Files do not open here", { exact: true })).toHaveCount(0);
  await addressField.press("Enter");
  await expect(tile.getByText("Only http and https addresses open", { exact: true })).toBeVisible();
  assert.deepEqual(
    sent("open").map((message) => message.address),
    ["file:///etc/hosts", "javascript:alert(1)"],
    "what the owner types is sent for the engine to decide",
  );
  await addressField.fill(DASHBOARD);
  await addressField.press("Enter");
  await expect.poll(() => sent("open").map((message) => message.address).at(-1)).toBe(DASHBOARD);
  await expect(addressField).toHaveValue(DASHBOARD);
  await expect(tile.getByText("Only http and https addresses open", { exact: true })).toHaveCount(0);
  await expect(lineButton("Back")).toBeEnabled();
  await lineButton("Back").click();
  await expect(addressField, "Back works in a goblin's tab while the owner drives").toHaveValue(LOGIN);
  await lineButton("Forward").click();
  await expect(addressField).toHaveValue(DASHBOARD);
  await lineButton("Reload").click();
  await expect.poll(() => sent("go").map((message) => message.to)).toEqual(["back", "forward", "reload"]);
  await addressField.fill(`${origin}/`);
  await addressField.press("Enter");
  await expect(tile.getByText("The engine's own address does not open here", { exact: true }), "the engine's refusal reads like the tile's own").toBeVisible();
  await expect(addressField, "the refused address stays in the field").toHaveValue(`${origin}/`);
  await review("browser-engine-refused", tile.getByText("The engine's own address does not open here", { exact: true }), ["desktop"]);
  await addressField.press("Escape");
  await expect(addressField, "Escape puts the page's own address back").toHaveValue(DASHBOARD);
  await expect(tile.getByText("The engine's own address does not open here", { exact: true })).toHaveCount(0);

  await canvas.focus();
  const keysBeforeLeaving = sent("key").length;
  await page.keyboard.press("F8");
  await expect(releaseControl, "F8 leaves the page for the tile's controls").toBeFocused();
  assert.equal(sent("key").length, keysBeforeLeaving, "the leave key never reaches the page");

  const releasesBefore = sent("release").length;
  await releaseControl.click();
  await expect.poll(() => sent("release").length).toBe(releasesBefore + 1);
  await expect(tile.getByText("Nobody is acting", { exact: true })).toBeVisible();
  await expect(addressField).not.toBeEditable();
  await expect(lineButton("Back")).toBeDisabled();
  await expect(canvas).not.toHaveAttribute("tabindex");
  const inputsAfterRelease = inputs().length;
  const navigationsAfterRelease = navigations().length;
  await canvas.click();
  await page.keyboard.type("after");
  assert.equal(inputs().length, inputsAfterRelease, "nothing reaches the page after release");
  assert.equal(navigations().length, navigationsAfterRelease, "a goblin's tab is not navigated after release");

  await tabButton(2).click();
  await expect(tabButton(2)).toHaveAttribute("aria-expanded", "true");
  await expect(tabRow(PIP_ROW)).toHaveAttribute("aria-current", "page");
  await expect(tabRow(PIP_ROW), "the tab list opens on the shown tab").toBeFocused();
  await expect(tabRow(PIP_ROW).getByText("Pip", { exact: true }), "the tab list names each tab's owner").toBeVisible();
  await expect(tabRow("Vite app").getByText("You", { exact: true })).toBeVisible();
  await expect(canvas, "the tab list takes the page's place and is never drawn over it").toBeHidden();
  await expect(tabList.getByRole("button", { name: "Close Dashboard", exact: true }), "a goblin's tab is not closed from the tile").toHaveCount(0);
  await review("browser-tabs", tabList, ["desktop", "phone"], openTabList);

  const pointersBeforeMyTab = sent("pointer").length;
  const takesBeforeMyTab = sent("take").length;
  await tabRow("Vite app").click();
  await expect.poll(() => sent("tab").at(-1)).toMatchObject({ action: "show", tab: MY_TAB });
  await expect(addressField).toHaveValue(UNLISTED);
  await expect(tabButton(2), "choosing a tab hands focus back to the tab button").toBeFocused();
  await expect(tile.getByText("Not a site of this project", { exact: true }), "an unlisted loopback address is marked").toBeVisible();
  await expect(addressLine.getByText("Pip", { exact: true }), "the owner's tab names no goblin").toHaveCount(0);
  await expect(takeControl, "the owner's tab has nothing to take").toHaveCount(0);
  await expect(addressField, "the owner's tab navigates without control").toBeEditable();
  await expect(page.getByRole("application", { name: `Page ${UNLISTED} in your tab`, exact: true })).toBeVisible();
  await waitForLive();
  await review("browser-own-tab", tile.getByText("Not a site of this project", { exact: true }), ["desktop", "phone"], showMyTab);
  await lineButton("Back").click();
  await expect(addressField).toHaveValue(SITE);
  await expect(tile.getByText("Not a site of this project", { exact: true }), "the project's own site is not marked").toHaveCount(0);
  await lineButton("Forward").click();
  await expect(addressField).toHaveValue(UNLISTED);
  await lineButton("Reload").click();
  await addressField.fill("http://localhost:3000/settings");
  await addressField.press("Enter");
  await expect(addressField).toHaveValue("http://localhost:3000/settings");
  const myBox = await canvas.boundingBox();
  await page.mouse.click(myBox.x + myBox.width / 2, myBox.y + myBox.height / 2);
  await expect.poll(() => sent("pointer").length, { message: "the owner's own tab takes his pointer without control" }).toBeGreaterThan(pointersBeforeMyTab);
  assert.ok(navigations().every((message) => message.isOwner || message.isOwnTab), "every navigation was in the owner's tab or under his control");
  assert.ok(inputs().every((message) => message.isOwner || message.isOwnTab), "every input was in the owner's tab or under his control");
  assert.equal(sent("take").length, takesBeforeMyTab, "the owner's tab never asked for control");

  await showTab("Dashboard");
  await expect(addressField).toHaveValue(DASHBOARD);
  await expect(openInMyTab).toBeEnabled();
  await openInMyTab.click();
  await expect.poll(() => sent("tab").at(-1), { message: "Open in my tab copies the address" }).toEqual(expect.objectContaining({ action: "new", address: DASHBOARD }));
  await expect(tabButton(3)).toBeVisible();
  await expect(addressField).toHaveValue(DASHBOARD);
  await expect(addressField, "the copy is the owner's own tab").toBeEditable();
  await expect(addressLine.getByText("Pip", { exact: true })).toHaveCount(0);
  assert.equal(sent("take").length, takesBeforeMyTab, "copying the address takes no control");

  await tabButton(3).click();
  await tabList.getByRole("button", { name: "New tab", exact: true }).click();
  await expect(tabButton(4)).toBeVisible();
  await expect(addressField, "a new tab with no address is blank and ready for one").toHaveValue("about:blank");
  await tabButton(4).click();
  await tabList.getByRole("button", { name: "New tab", exact: true }).click();
  await expect(tabButton(5)).toBeVisible();
  await tabButton(5).click();
  await expect(tabList.getByRole("button", { name: "New tab", exact: true }), "a fifth tab of the owner's is not offered").toBeDisabled();
  await tabRow(PIP_ROW).click();
  await expect(openInMyTab, "a fifth tab of the owner's is not offered from a goblin's tab").toBeDisabled();
  await tabButton(5).click();
  await tabList.getByRole("button", { name: "Close localhost:3000", exact: true }).first().click();
  await expect(tabButton(4)).toBeVisible();
  await expect(tabList.getByRole("button", { name: "New tab", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(tabList).toHaveCount(0);
  await expect(tabButton(4), "Escape closes the tab list and hands focus back").toBeFocused();

  await page.keyboard.press("Enter");
  await expect(tabList).toBeVisible();
  await expect(tabRow(PIP_ROW), "the tab list opens on the shown tab by keyboard too").toBeFocused();
  await page.keyboard.press("Tab");
  await expect(tabRow(COPY_ROW)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(addressField, "a tab is chosen by keyboard").toHaveValue(DASHBOARD);
  await expect(addressField, "the chosen tab is the owner's own, so its address takes typing").toBeEditable();
  await expect(tabButton(4)).toBeFocused();
  for (let presses = 0; presses < 4 && !(await addressField.evaluate((field) => field === document.activeElement)); presses += 1) await page.keyboard.press("Tab");
  await expect(addressField, "the address line is walked by keyboard").toBeFocused();
  await page.keyboard.press("Control+a");
  await page.keyboard.type(SITE);
  await page.keyboard.press("Enter");
  await expect(addressField).toHaveValue(SITE);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(lineButton("Reload")).toHaveCSS("transition-duration", "0s");
  await tabButton(4).click();
  await expect(tabRow(PIP_ROW)).toHaveCSS("transition-duration", "0s");
  await expect
    .poll(() => tabList.locator("picture img").evaluateAll((images) => images.filter((image) => !image.currentSrc.endsWith(".png")).length), { message: "with reduced motion a goblin's portrait rests" })
    .toBe(0);
  await page.keyboard.press("Escape");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  Object.assign(atlas, atlasBrowser());
  await closeBrowser();
  await openBrowser("Atlas");
  await waitForLive();
  await takeAndGrant();
  const ticketsBeforePhone = tickets().length;
  const releasesBeforePhone = sent("release").length;
  await resize(PHONE);
  await expect.poll(() => sent("release").length, { message: "a phone width hands control back" }).toBe(releasesBeforePhone + 1);
  await expect(tile.getByText("Control needs a wider screen", { exact: true })).toBeVisible();
  await expect(takeControl).toHaveCount(0);
  await waitForLive();
  assert.ok(tickets().length > ticketsBeforePhone);
  await expect(lineButton("Back"), "back folds into a menu at phone width").toHaveCount(0);
  await expect(lineButton("Reload"), "reload stays on the line at phone width").toBeVisible();
  await expect(openInMyTab, "a goblin's address can still be copied at phone width").toBeEnabled();
  await showTab("Vite app");
  await expect(addressField, "tab switching works at phone width").toHaveValue(UNLISTED);
  await lineButton("Back and forward").click();
  await expect(lineButton("Back and forward")).toHaveAttribute("aria-expanded", "true");
  await review("browser-phone-menu", addressLine.getByRole("group", { name: "Back and forward", exact: true }), ["phone"]);
  await resize(PHONE);
  await showMyTab();
  await lineButton("Back and forward").click();
  await addressLine.getByRole("group", { name: "Back and forward", exact: true }).getByRole("button", { name: "Back", exact: true }).click();
  await expect(addressField).toHaveValue(SITE);
  await expect(addressLine.getByRole("group", { name: "Back and forward", exact: true }), "the menu folds away once used").toHaveCount(0);
  const goesBeforePhoneReload = sent("go").length;
  await lineButton("Reload").click();
  await expect.poll(() => sent("go").length, { message: "reload works at phone width" }).toBe(goesBeforePhoneReload + 1);
  await expect(canvas, "the page takes no input at phone width").not.toHaveAttribute("tabindex");
  const inputsAtPhone = inputs().length;
  await canvas.click();
  assert.equal(inputs().length, inputsAtPhone, "the page takes no input at phone width");
  await resize(DESKTOP);
  await waitForLive();

  Object.assign(atlas, atlasBrowser());
  await closeBrowser();
  await openBrowser("Atlas");
  await waitForLive();
  await takeAndGrant();
  const closingSocket = lastSocket();
  const releasesBeforeClose = sent("release").length;
  await closeBrowser();
  await expect.poll(() => sent("release").length, { message: "closing the tile hands control back" }).toBe(releasesBeforeClose + 1);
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

  tell({ type: "page", address: LOGIN });
  await tile.getByText("Unexpected browser message", { exact: true }).waitFor();
  await expect.poll(() => lastSocket().isClosed, { message: "a page that names no tab closes the socket" }).toBe(true);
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
    "Browser tile check passed against the fixture controller: project choice, not served, live frames paced by acknowledgement, the address line with the tab count, back, forward, reload and the full address, a goblin's tab read only and named for its goblin even when idle, no input or navigation while watching, input and navigation only after the grant in page pixels, the leave key, addresses sent as typed and refused by the engine in one line, Escape restoring the address, the tab list in place of the page, the owner's tab navigating without control, an unlisted loopback address marked, Open in my tab copying the address without control, four tabs of the owner's at most, closing his tab, the tab list by keyboard, reduced motion, back and forward folded into a menu at phone width with tab switching and reload working and page input off, release on button, phone width and close, disconnect and reconnect, unexpected messages, oversized frame, closed, no browser running, no credential in an address or storage, both themes at desktop and phone width.",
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
