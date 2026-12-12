import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, SITES_SCANNED_AT } from "./feature-driver.mjs";
import { fixtureTab, isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const MAPLE = "Maple Lane Bakery";
const QUIET = "http://localhost:4100/";
const LONG_NAME = `<img src=x onerror="document.title='owned'"><b>Order history</b> ${"for every branch ".repeat(10)}`;

const fixture = fixtureFor("browsers");
const sites = fixture.sites;
const servedList = structuredClone(sites.list);
const pictureDigest = servedList.sites[0].picture.sha256;
fixture.sites = null;

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block", timezoneId: "UTC" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  if (message.type() !== "error") return;
  if (isUnservedRoute(message.location().url) || fixture.failedOnPurpose.has(message.location().url)) return;
  errors.push(message.text());
});
const pictureRequests = [];
page.on("request", (request) => {
  if (request.url().includes("/v2/browsers/sites/pictures/")) pictureRequests.push({ url: request.url(), token: request.headers()["x-goblins-token"] });
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const tile = page.locator('[data-feature="browser"]');
const cards = page.locator('[data-feature="browser-sites"]');
const addressField = tile.getByRole("textbox", { name: "Address", exact: true });
const title = page.getByRole("region", { name: "Browser", exact: true }).locator("header");
const card = (name) => cards.getByRole("button", { name: new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`) });
const sent = (type) => fixture.browserMessages.filter((message) => message.type === type);
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = async () => {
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

const openTool = async () => {
  await crew.getByRole("button", { name: "Search", exact: true }).click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Browser", exact: true }).click();
  await tile.getByRole("button", { name: /^Atlas/ }).waitFor();
};

const openToolAnywhere = async () => {
  if ((await tile.count()) > 0) return;
  await page.getByRole("button", { name: "New tile", exact: true }).first().click();
  await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Browser", exact: true }).click();
  await tile.getByRole("button", { name: /^Atlas/ }).waitFor();
};

const closeTile = async () => {
  await tile.getByRole("button", { name: "Close tile", exact: true }).click();
  await expect(tile).toHaveCount(0);
};

function picturesOutsideCards() {
  return [...document.querySelectorAll("[data-feature='browser-sites'] img[src^='blob:']")]
    .filter((image) => !image.closest("[data-picture]"))
    .map((image) => image.src)
    .concat(
      [...document.querySelectorAll("[data-feature='browser-sites'] [data-picture]")].flatMap((frame) => {
        const outer = frame.closest("button").getBoundingClientRect();
        return [...frame.querySelectorAll("img")]
          .map((image) => image.getBoundingClientRect())
          .filter((box) => box.left < outer.left || box.right > outer.right || box.top < outer.top || box.bottom > outer.bottom)
          .map((box) => `${box.left},${box.top}`);
      }),
    );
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
      assert.deepEqual(await page.evaluate(picturesOutsideCards), [], `${name} ${theme} ${label}: every picture stays inside its card's frame`);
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

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();

  await openTool();
  await expect(tile.getByRole("group", { name: "Projects", exact: true })).toBeVisible();
  await expect(cards, "where the engine does not serve sites the empty tile has no cards").toHaveCount(0);
  await expect(tile.getByRole("alert"), "and no error").toHaveCount(0);
  await review("browser-no-sites", tile.getByRole("button", { name: /^Atlas/ }), ["desktop", "phone"], openToolAnywhere);
  await closeTile();

  fixture.sites = sites;
  await openTool();
  await card(MAPLE).waitFor();
  await expect(card(MAPLE)).toHaveAccessibleName(`${MAPLE}, Atlas, Pip, Captured 10:40 AM`);
  await expect(card(MAPLE).getByText(MAPLE, { exact: true }), "the card names the site").toBeVisible();
  await expect(card(MAPLE).getByText("Atlas", { exact: true }), "its project").toBeVisible();
  await expect(card(MAPLE).getByText("Pip", { exact: true }), "the goblins working on it").toBeVisible();
  await expect(card(MAPLE).getByText("Captured 10:40 AM", { exact: true }), "and when its picture was taken").toBeVisible();
  const maplePicture = card(MAPLE).locator("[data-picture] img");
  await expect.poll(() => maplePicture.evaluate((image) => image.complete && image.naturalWidth)).toBe(640);
  await expect(maplePicture).toHaveCSS("opacity", "1");
  assert.ok(pictureRequests.length > 0 && pictureRequests.every((request) => request.url === `${origin}/v2/browsers/sites/pictures/${pictureDigest}`), "a picture is asked for from the engine's route by its digest");
  assert.ok(pictureRequests.every((request) => request.token === "browser-test-token" && !request.url.includes("token")), "with the owner's header and no token in the address");
  assert.ok(await maplePicture.evaluate((image) => image.src.startsWith("blob:")), "the picture is drawn from the bytes the route returned");

  await expect(card(QUIET), "a site with no name is named by its address").toHaveAccessibleName(`${QUIET}, Studio, Not answering since 10:43 AM`);
  const quietPicture = card(QUIET).locator("[data-picture] img");
  await expect.poll(() => quietPicture.evaluate((image) => image.complete && image.naturalWidth), { message: "a site that does not answer keeps its picture" }).toBe(640);
  await expect(quietPicture, "dimmed").toHaveCSS("opacity", "0.5");
  await expect(card(QUIET).getByText("Not answering since 10:43 AM", { exact: true })).toBeVisible();
  const first = await card(MAPLE).boundingBox();
  const second = await card(QUIET).boundingBox();
  assert.ok(first.y === second.y && first.x < second.x, "cards run side by side on a desktop, newest first");
  await review("browser-sites", card(QUIET).locator("[data-picture] img"), ["desktop", "phone"], openToolAnywhere);
  await resize(PHONE);
  await openToolAnywhere();
  const phoneFirst = await card(MAPLE).boundingBox();
  const phoneSecond = await card(QUIET).boundingBox();
  assert.ok(phoneSecond.y > phoneFirst.y + phoneFirst.height - 1 && Math.abs(phoneFirst.x - phoneSecond.x) <= 1, "cards run one to a row at phone width");
  const row = await cards.locator(".grid-site-cards").boundingBox();
  assert.ok(Math.abs(phoneFirst.width - row.width) <= 1 && Math.abs(phoneSecond.width - row.width) <= 1, "each card fills its row at phone width");
  await resize(DESKTOP);
  await openToolAnywhere();

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(card(MAPLE)).toHaveCSS("transition-duration", "0s");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  await closeTile();
  sites.list = {
    ...servedList,
    sites: [
      { ...servedList.sites[0], id: "long", name: LONG_NAME, name_from: "page" },
      ...Array.from({ length: 23 }, (_, index) => ({ ...servedList.sites[1], id: `quiet-${index}`, address: `http://localhost:${5000 + index}/` })),
    ],
  };
  await openTool();
  const long = cards.getByRole("button").first();
  await expect(long.getByText(/^<img src=x/), "a long name is drawn as plain text").toBeVisible();
  const shownName = await long.getByText(/^<img src=x/).textContent();
  assert.equal(Array.from(shownName).length, 64, "a long name is cut");
  assert.ok(shownName.endsWith("…"), "and says it was cut");
  await expect(cards.locator("b"), "no markup from a name becomes an element").toHaveCount(0);
  await expect(cards.locator("img[src='x']")).toHaveCount(0);
  assert.notEqual(await page.title(), "owned");
  await expect(cards.getByRole("button"), "a full list of 24 cards").toHaveCount(24);
  await review("browser-sites-long", long, ["desktop"]);
  await closeTile();

  for (const [reason, list] of [
    ["a list of 25 sites", { ...servedList, sites: [...sites.list.sites, servedList.sites[0]] }],
    ["a list with an unknown field", { ...servedList, owner: "someone" }],
    ["a site with an unknown field", { ...servedList, sites: [{ ...servedList.sites[0], url: "https://example.org/" }] }],
  ]) {
    sites.list = list;
    await openTool();
    await expect(tile.getByRole("alert"), reason).toHaveText("The controller returned sites this screen does not understand.");
    await expect(cards).toHaveCount(0);
    await closeTile();
  }

  sites.list = structuredClone(servedList);
  fixture.browsers.set("studio", { siteOrigins: ["http://localhost:4100"], startedBy: null, tabs: [], shown: null, grantsControl: true, closeReason: null });
  await openTool();
  await card(QUIET).focus();
  await page.keyboard.press("Enter");
  await expect(title.getByText("Studio", { exact: true }), "another project's card binds the tile there").toBeVisible();
  await expect.poll(() => sent("tab").at(-1), { message: "and opens a tab of the owner's at the site" }).toEqual(expect.objectContaining({ id: "studio", action: "new", address: QUIET }));
  await expect(addressField).toHaveValue(QUIET);
  await expect(addressField, "the opened tab is the owner's own").toBeEditable();
  await expect(tile.getByText("Not a site of this project", { exact: true }), "the site is the project's own").toHaveCount(0);
  await expect(tile.getByRole("button", { name: "1 tab", exact: true })).toBeVisible();
  await closeTile();

  await openTool();
  await card(MAPLE).click();
  await expect(title.getByText("Atlas", { exact: true })).toBeVisible();
  await expect.poll(() => sent("tab").at(-1)).toEqual(expect.objectContaining({ id: "atlas", action: "new", address: "http://localhost:3000/" }));
  await expect(addressField).toHaveValue("http://localhost:3000/");
  await expect(tile.getByRole("button", { name: "3 tabs", exact: true })).toBeVisible();
  const opensToAtlas = sent("tab").filter((message) => message.id === "atlas" && message.action === "new").length;
  await closeTile();
  await openTool();
  await tile.getByRole("button", { name: /^Atlas/ }).click();
  await expect(addressField).toHaveValue("http://localhost:3000/login");
  assert.equal(sent("tab").filter((message) => message.id === "atlas" && message.action === "new").length, opensToAtlas, "choosing a project opens no tab of its own accord");
  await closeTile();

  const atlas = fixture.browsers.get("atlas");
  atlas.tabs.push(
    ...Array.from({ length: 2 }, (_, index) => fixtureTab({ id: `full-${index}`, owner: "you", title: "Full", addresses: ["http://localhost:3000/full"] })),
  );
  await openTool();
  await card(MAPLE).click();
  await expect(tile.getByText("Four of your tabs are open", { exact: true }), "a card never opens a fifth tab of the owner's").toBeVisible();
  assert.equal(sent("tab").filter((message) => message.id === "atlas" && message.action === "new").length, opensToAtlas);
  await closeTile();

  assert.ok(SITES_SCANNED_AT > 0);
  assert.deepEqual(errors, []);
  console.log(
    "Browser site cards check passed against the fixture controller: no cards and no error where the engine does not serve sites, a card per site with its name or address, its project, its goblins and when its picture was taken, the picture fetched by digest with the owner's header and kept inside its card, a site that does not answer keeping its dimmed picture with the time, side by side on a desktop and one to a row at phone width, a long name cut and drawn as plain text, at most 24 cards, a list or a site with an unknown field refused, another project's card binding the tile there and opening the owner's tab at the site by keyboard, a project chosen by name opening no tab, no fifth tab of the owner's, reduced motion, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "browser-sites-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
