import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect, firefox, webkit } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin, PAIRING_CODE, PHONE_ORIGIN, phoneDevice, phoneQrSvg, servePhone } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const ENGINES = { chromium, firefox, webkit };
const CLIPBOARD_GRANTS = { chromium: ["clipboard-read", "clipboard-write"], firefox: [], webkit: ["clipboard-read"] };
const engine = process.env.GOBLINS_TEST_ENGINE ?? "chromium";
assert.ok(Object.hasOwn(ENGINES, engine), `GOBLINS_TEST_ENGINE is one of ${Object.keys(ENGINES).join(", ")}`);
const output = process.env.GOBLINS_SCREENSHOT_DIR;
const OWNER_LISTENER_CONTENT_SECURITY_POLICY =
  "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'";
const INDEX = readFileSync(new URL("../dist/index.html", import.meta.url));
const GROUPED_CODE = "7K3M-Q9XD-2HRT";
const SHORT_LIVED_CODE = "W4NE8BCFJKQ1";
const COMMAND = "tailscale serve --bg --https=443 http://127.0.0.1:47100";
const PICTURE_PREFIX = "data:image/svg+xml;charset=utf-8,";
const HOSTILE_LABEL = `<img src=x onerror="top.phoneOwned='label'">`;
const LEAK_HOST = "https://leak.example.test";
const HOSTILE_QR = [
  `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="37" height="37" viewBox="0 0 37 37" onload="top.phoneOwned='onload'">`,
  `<script>top.phoneOwned='script'</script>`,
  `<rect width="37" height="37" fill="#fff" onmouseover="top.phoneOwned='hover'"/>`,
  `<image href="${LEAK_HOST}/qr.png" xlink:href="${LEAK_HOST}/qr-legacy.png" width="4" height="4"/>`,
  `<foreignObject width="37" height="37"><iframe xmlns="http://www.w3.org/1999/xhtml" src="${LEAK_HOST}/frame"></iframe></foreignObject>`,
  `<path d="M4 4h7v7H4Z"/></svg>`,
].join("");

const fixture = fixtureFor("ready");
const errors = [];
const consoleTexts = [];
const requestedAddresses = [];
const leaks = [];
const browser = await ENGINES[engine].launch({ headless: true, executablePath: engine === "chromium" ? process.env.GOBLINS_TEST_CHROMIUM : undefined });
const context = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
await context.grantPermissions(CLIPBOARD_GRANTS[engine], { origin });
const page = await context.newPage();
page.on("pageerror", (error) => errors.push(error.message));
page.on("request", (request) => requestedAddresses.push(request.url()));
page.on("console", (message) => {
  consoleTexts.push(message.text());
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
await fixture.install(page);
await page.route(
  (address) => address.origin === origin && address.pathname === "/",
  (route) => route.fulfill({ status: 200, contentType: "text/html", headers: { "content-security-policy": OWNER_LISTENER_CONTENT_SECURITY_POLICY }, body: INDEX }),
);
await page.route(`${LEAK_HOST}/**`, (route) => {
  leaks.push(route.request().url());
  return route.abort();
});

const crew = page.getByRole("complementary", { name: "Crew" });
const settings = page.locator('[data-feature="settings"]');
const tile = page.locator('[data-feature="phone"]');
const pairingView = page.locator('[data-feature="phone-pairing"]');
const form = page.locator('[data-feature="phone-setup"]');
const button = (name) => tile.getByRole("button", { name, exact: true });
const field = (name) => tile.getByRole("textbox", { name, exact: true });
const group = (name) => tile.getByRole("group", { name, exact: true });
const deviceRow = (label) => group("Devices").locator(":scope > div").filter({ hasText: label });
const picture = tile.getByRole("img", { name: "Pairing picture", exact: true });
const sentTo = (address) => fixture.requests.filter((request) => request.path === address);
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
const copiedNotes = page.getByRole("status").filter({ hasText: /^Copied$/ });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
const pressWithKeyboard = async (locator) => {
  await locator.focus();
  await page.keyboard.press("Enter");
};
const typeWithKeyboard = async (locator, text) => {
  await locator.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("Backspace");
  await page.keyboard.type(text);
};
const selectWithPointer = async (locator) => {
  await locator.scrollIntoViewIfNeeded();
  const lines = await locator.evaluate((element) => {
    const range = document.createRange();
    range.selectNodeContents(element);
    return [...range.getClientRects()].filter((rect) => rect.width > 0).map(({ x, y, width, height }) => ({ x, y, width, height }));
  });
  const [first, last] = [lines[0], lines.at(-1)];
  await page.mouse.move(first.x + 1, first.y + first.height / 2);
  await page.mouse.down();
  await page.mouse.move(last.x + last.width - 1, last.y + last.height / 2, { steps: 8 });
  await page.mouse.up();
};
const focusedName = () => page.evaluate(() => document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.textContent ?? "");
const pictureDocument = async () => decodeURIComponent((await picture.getAttribute("src")).slice(PICTURE_PREFIX.length));
const pictureLoaded = () => picture.evaluate(async (image) => {
  await image.decode();
  return image.complete && image.naturalWidth > 0;
});

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui input, .ui img, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function smallTargets() {
  return [...document.querySelectorAll('[data-feature="phone"] button')]
    .map((button) => ({ button, box: button.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ button, box }) => `${button.getAttribute("aria-label") ?? button.textContent}:${Math.round(box.width)}x${Math.round(box.height)}`);
}

const review = async (name, redrawn = null) => {
  let shownWidth = "desktop";
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await tile.waitFor();
      if (redrawn && width !== shownWidth) {
        await expect(redrawn.view, "a tile drawn again at another width starts without what was open in it").toHaveCount(0);
        await redrawn.reopen();
      }
      shownWidth = width;
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${width}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${width}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${name} ${theme} ${width}: every control is on screen`);
      if (width === "phone") assert.deepEqual(await page.evaluate(smallTargets), [], `${name} ${theme}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}-${engine}.png`), fullPage: true });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
  if (redrawn) {
    await expect(redrawn.view).toHaveCount(0);
    await redrawn.reopen();
  }
};

const expectCodeOnlyInTile = async (grouped, raw) => {
  await expect(page.getByText(grouped, { exact: true })).toHaveCount(1);
  await expect(pairingView.getByText(grouped, { exact: true })).toHaveCount(1);
  const outsideTheTile = await page.evaluate(() => {
    const kept = [location.href, document.title, document.cookie, JSON.stringify({ ...localStorage }), JSON.stringify({ ...sessionStorage })];
    const shown = [...document.querySelectorAll("body *")].filter((element) => !element.closest('[data-feature="phone"]') && element.children.length === 0).map((element) => element.textContent);
    return [...kept, ...shown].join("\n");
  });
  for (const text of [grouped, raw]) {
    assert.ok(!outsideTheTile.includes(text), "the code is not kept in storage, the address, the title or any other part of the page");
    assert.ok(!consoleTexts.some((line) => line.includes(text)), "the code is never logged");
    assert.ok(!requestedAddresses.some((address) => address.includes(text)), "the code is never put in an address");
  }
};

const expectCodeGone = async (grouped, raw) => {
  await expect(pairingView).toHaveCount(0, { timeout: 12_000 });
  assert.ok(!(await page.locator("body").evaluate((body) => body.innerHTML)).includes(grouped), "the code is cleared from the page");
  assert.ok(!(await page.locator("body").evaluate((body) => body.innerHTML)).includes(raw));
  await expect(button("Pair phone")).toBeVisible();
};

const pair = async (label) => {
  await typeWithKeyboard(field("Phone name"), label);
  await page.keyboard.press("Enter");
  await pairingView.waitFor();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await pressWithKeyboard(crew.getByRole("button", { name: "Settings", exact: true }));
  await pressWithKeyboard(settings.getByRole("button", { name: /^Phone/ }));

  await tile.getByText("The phone is not reported yet", { exact: true }).waitFor();
  await expect(tile.getByRole("textbox"), "a phone the engine does not report offers no control").toHaveCount(0);
  await expect(tile.getByRole("button", { name: /^(Set address|Change|Pair phone|Revoke|Hide code|Retry)/ })).toHaveCount(0);
  await review("phone-unserved");

  servePhone(fixture, { origin: null, devices: [] });
  const unused = tile.getByRole("heading", { name: "Your phone connects here", exact: true });
  await unused.waitFor({ timeout: 10_000 });
  await expect(tile.getByRole("button"), "with nothing set up there is one button").toHaveText(["Set up"]);
  await review("phone-empty");
  await pressWithKeyboard(button("Set up"));
  await form.waitFor();
  await expect(group("Tailnet")).toBeVisible();
  await pressWithKeyboard(button("Back"));
  await unused.waitFor();

  servePhone(fixture, { origin: null, devices: [phoneDevice("phone-0", HOSTILE_LABEL, { status: "expired", push: false })] });
  await tile.getByText("Not set up", { exact: true }).waitFor({ timeout: 10_000 });
  await expect(tile.getByText("port 47100", { exact: true })).toBeVisible();
  await expect(group("Tailnet").getByText(/^Your phone reaches this machine only inside your tailnet/)).toBeVisible();
  await expect(group("Tailnet").locator("code")).toHaveText(COMMAND);
  await expect(button("Pair phone"), "nothing pairs before the address is set").toHaveCount(0);
  await expect(deviceRow(HOSTILE_LABEL)).toContainText("expired");
  await expect(tile.getByText(HOSTILE_LABEL, { exact: true }), "a label is drawn as text").toBeVisible();
  await expect(tile.locator("img"), "a label never becomes markup").toHaveCount(0);
  await review("phone-not-set-up");

  await selectWithPointer(group("Tailnet").locator("code"));
  await expect(copiedNotes).toHaveCount(1);
  await expect.poll(clipboard, { message: "the tailscale command is copied for the owner to run himself" }).toBe(COMMAND);
  await expect(copiedNotes).toHaveCount(0);
  await page.evaluate(() => document.getSelection()?.removeAllRanges());

  const openAddressForm = async () => {
    await pressWithKeyboard(button("Set address"));
    await form.waitFor();
  };
  await openAddressForm();
  await review("phone-setup", { view: form, reopen: openAddressForm });
  await expect(field("Address")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(field("Port")).toBeFocused();
  await expect(field("Port")).toHaveValue("47100");
  await page.keyboard.press("Tab");
  assert.equal(await focusedName(), "Cancel");
  await page.keyboard.press("Tab");
  assert.equal(await focusedName(), "Save");

  for (const address of ["http://box.example.ts.net", "box.example.ts.net", `${PHONE_ORIGIN}/phone`, `${PHONE_ORIGIN}/#code=1`, "https://owner:pass@box.example.ts.net"]) {
    await typeWithKeyboard(field("Address"), address);
    await page.keyboard.press("Enter");
    await expect(form.getByRole("alert")).toHaveText("Not an https address");
  }
  assert.equal(sentTo("/v2/phone/setup").length, 0, "the page refuses what is not an https origin before it is sent");
  await typeWithKeyboard(field("Address"), `${PHONE_ORIGIN}/`);
  await typeWithKeyboard(field("Port"), "port");
  await page.keyboard.press("Enter");
  await expect(form.getByRole("alert")).toHaveText("Not a port");
  await typeWithKeyboard(field("Port"), "80");
  await page.keyboard.press("Enter");
  await expect(form.getByRole("alert"), "the engine's own refusal is shown in its words").toHaveText("port 80 is reserved; choose one from 1024 to 65535");
  assert.deepEqual(sentTo("/v2/phone/setup").map((request) => request.body), [{ origin: PHONE_ORIGIN, port: 80 }]);
  await typeWithKeyboard(field("Port"), "47100");
  await pressWithKeyboard(form.getByRole("button", { name: "Save", exact: true }));
  await expect(form).toHaveCount(0);
  await tile.getByText("Running", { exact: true }).waitFor();
  await expect(group("Address").getByText(PHONE_ORIGIN, { exact: true })).toBeVisible();
  assert.deepEqual(sentTo("/v2/phone/setup").at(-1).body, { origin: PHONE_ORIGIN, port: 47100 });

  await expect(field("Phone name")).toHaveValue("Phone");
  await expect(button("Pair phone")).toHaveAttribute("data-keycap", "");
  await pair("Pocket phone");
  assert.deepEqual(sentTo("/v2/phone/pairing").map((request) => request.body), [{ label: "Pocket phone" }]);
  await expect(pairingView.getByText(GROUPED_CODE, { exact: true })).toBeVisible();
  await expect(pairingView.getByText(`${PHONE_ORIGIN}/`, { exact: true })).toBeVisible();
  await expect(pairingView.getByText(/^Expires \d{1,2}:\d{2}\s[AP]M$/)).toBeVisible();
  assert.ok((await picture.getAttribute("src")).startsWith(PICTURE_PREFIX), "the picture is drawn from a data address");
  assert.equal(await pictureDocument(), phoneQrSvg(), "the picture is the engine's document, unchanged");
  assert.ok(await pictureLoaded(), "the picture draws under the owner listener's content security policy");
  await expect(button("Pair phone"), "one code at a time").toHaveCount(0);
  await expect(deviceRow("Pocket phone")).toContainText("waiting for its code", { timeout: 10_000 });
  await expectCodeOnlyInTile(GROUPED_CODE, PAIRING_CODE);

  await selectWithPointer(pairingView.getByText(GROUPED_CODE, { exact: true }));
  await expect(copiedNotes, "copying says Copied and never the code").toHaveCount(1);
  await expectCodeOnlyInTile(GROUPED_CODE, PAIRING_CODE);
  await expect.poll(clipboard, { message: "selecting the code copies it" }).toBe(GROUPED_CODE);
  await expect(copiedNotes).toHaveCount(0);
  await page.evaluate(() => document.getSelection()?.removeAllRanges());

  Object.assign(fixture.phone.devices.find((device) => device.id === "pairing-1"), { status: "paired", last_seen_at_ms: Date.now(), push: true });
  await expectCodeGone(GROUPED_CODE, PAIRING_CODE);
  await expect(deviceRow("Pocket phone")).toContainText("seen just now, push on");

  fixture.phone.codes = [SHORT_LIVED_CODE];
  fixture.phone.pairingLifetimeMs = 4_000;
  await pair("Spare phone");
  await expect(pairingView.getByText("W4NE-8BCF-JKQ1", { exact: true })).toBeVisible();
  await expectCodeGone("W4NE-8BCF-JKQ1", SHORT_LIVED_CODE);
  await expect(deviceRow("Spare phone")).toContainText("expired", { timeout: 10_000 });
  await expect(deviceRow("Spare phone").getByRole("button")).toHaveCount(0);

  fixture.phone.codes = [PAIRING_CODE];
  fixture.phone.pairingLifetimeMs = 10 * 60_000;
  await pair("Tablet");
  await pressWithKeyboard(pairingView.getByRole("button", { name: "Hide code", exact: true }));
  await expectCodeGone(GROUPED_CODE, PAIRING_CODE);

  await pair("Desk phone");
  await pressWithKeyboard(settings.getByRole("button", { name: "Close tile", exact: true }));
  await expect(tile).toHaveCount(0);
  assert.ok(!(await page.locator("body").evaluate((body) => body.innerHTML)).includes(GROUPED_CODE), "closing the tile clears the code");
  // Settings opens again where it was left.
  await pressWithKeyboard(crew.getByRole("button", { name: "Settings", exact: true }));
  await tile.getByText("Running", { exact: true }).waitFor();
  await expect(pairingView, "a reopened tile does not bring the code back").toHaveCount(0);
  await expect(button("Pair phone")).toBeVisible();

  fixture.phone.qrSvg = HOSTILE_QR;
  await pair("Test phone");
  assert.equal(await pictureDocument(), HOSTILE_QR);
  assert.ok(await pictureLoaded(), "a picture carrying a script still draws as a picture");
  await picture.hover();
  await picture.click();
  await settle();
  assert.equal(await page.evaluate(() => "phoneOwned" in window), false, "no script and no event attribute in the picture ever runs");
  await expect(page.locator(".ui script, .ui svg script, .ui foreignObject, .ui iframe")).toHaveCount(0);
  assert.deepEqual(leaks, [], "the picture reaches nothing outside itself");
  await pressWithKeyboard(pairingView.getByRole("button", { name: "Hide code", exact: true }));
  fixture.phone.qrSvg = phoneQrSvg();

  const pairForReview = () => pair("Review phone");
  await pairForReview();
  await review("phone-pairing", { view: pairingView, reopen: pairForReview });
  await pressWithKeyboard(pairingView.getByRole("button", { name: "Hide code", exact: true }));

  fixture.phone.pairingRefusal = "pairing is refused while Away is on";
  await typeWithKeyboard(field("Phone name"), "Away phone");
  await page.keyboard.press("Enter");
  await expect(group("Pairing").getByRole("alert")).toHaveText("pairing is refused while Away is on");
  await expect(pairingView).toHaveCount(0);
  fixture.phone.pairingRefusal = null;

  fixture.phone.revokeRefusal = "the phone's sessions could not be closed; try again";
  await pressWithKeyboard(tile.getByRole("button", { name: "Revoke Desk phone", exact: true }));
  await expect(group("Devices").getByRole("alert")).toHaveText("the phone's sessions could not be closed; try again");
  await expect(deviceRow("Desk phone")).toContainText("waiting for its code");
  fixture.phone.revokeRefusal = null;
  await pressWithKeyboard(tile.getByRole("button", { name: "Revoke Desk phone", exact: true }));
  await expect(group("Devices").getByRole("alert")).toHaveCount(0);
  await expect(deviceRow("Desk phone")).toContainText("revoked", { timeout: 10_000 });

  await pressWithKeyboard(tile.getByRole("button", { name: "Revoke Pocket phone", exact: true }));
  await expect(deviceRow("Pocket phone")).toContainText("revoked", { timeout: 10_000 });
  await expect(deviceRow("Pocket phone").getByRole("button")).toHaveCount(0);
  assert.deepEqual(sentTo("/v2/phone/devices/pairing-1/revoke").map((request) => request.body), [{}]);
  await review("phone-running");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(button("Change")).toHaveCSS("transition-duration", "0s");
  await expect(button("Pair phone")).toHaveCSS("transition-duration", "0s");
  assert.deepEqual(await tile.evaluate((element) => element.getAnimations({ subtree: true }).filter((animation) => animation.playState === "running").length), 0, "nothing moves in the tile with reduced motion");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  fixture.phone.listener.running = false;
  await tile.getByText("Not running", { exact: true }).waitFor({ timeout: 10_000 });
  await expect(button("Pair phone"), "nothing pairs while the listener is down").toHaveCount(0);
  await expect(button("Change")).toBeVisible();
  await review("phone-not-running");
  fixture.phone.listener.running = true;
  await button("Pair phone").waitFor({ timeout: 10_000 });

  fixture.isOffline = true;
  const failure = tile.getByRole("alert");
  await failure.waitFor({ timeout: 20_000 });
  await expect(deviceRow("Pocket phone")).toBeVisible();
  fixture.isOffline = false;
  await failure.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(failure).toHaveCount(0);

  assert.equal(await page.evaluate(() => "phoneOwned" in window), false);
  assert.deepEqual(errors, []);
  console.log(
    `Phone settings browser check passed in ${engine} against the fixture controller: not reported yet with no control, one button with nothing set up, not set up, an address refused in the page and by the engine, running, the tailscale command copied on select, a code shown in groups with its address, picture and expiry and kept only in the tile, copied on select without announcing it, cleared when used, when it expires, when hidden and when the tile closes, a picture carrying a script drawn inert under the engine's content security policy, a refused pairing, a label drawn as text, a refused and a done revoke, not running, a failed read, keyboard, reduced motion, both themes at desktop and phone width.`,
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, `phone-settings-failure-${engine}.png`) });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
