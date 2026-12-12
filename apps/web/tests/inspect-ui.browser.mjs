import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { chromium } from "@playwright/test";
import { createFixtureController, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const builder = "http://localhost/assets/builder.png";
const missing = "http://localhost/assets/missing.png";
const browser = await chromium.launch({
  executablePath: process.env.GOBLINS_TEST_CHROMIUM,
  ignoreDefaultArgs: ["--hide-scrollbars"],
  args: ["--disable-features=OverlayScrollbar,OverlayScrollbars"],
});
try {
  const page = await browser.newPage();
  const release = Promise.withResolvers();
  await page.route("http://localhost/assets/**", async (route) => {
    await release.promise;
    if (route.request().url() === builder) await route.fulfill({ path: "src/assets/roster/portraits/builder.png" });
    else await route.fulfill({ status: 404, body: "" });
  });
  await page.setContent(
    `<main class="ui">
      <img src="${builder}"><img src="${builder}">
      <img src="${missing}" loading="lazy" width="16" height="16">
      <img src="http://localhost/assets/deferred.png" loading="lazy" width="16" height="16" style="position:absolute;top:100000px">
    </main>`,
    { waitUntil: "domcontentloaded" },
  );

  const inspection = page.evaluate(inspectUi);
  assert.deepEqual(await page.evaluate(() => Array.from(document.images, (image) => image.complete)), [false, false, false, false]);
  release.resolve();
  const { brokenImages } = await inspection;
  await page.evaluate(() => Promise.all([document.images[0].decode(), document.images[1].decode()]));
  assert.deepEqual(brokenImages, [missing], "only the visible 404 is broken while the portraits load and an offscreen image stays lazy");
  assert.deepEqual((await page.evaluate(inspectUi)).brokenImages, [missing], "a completed 404 is still reported");
  await page.setContent(`<main class="ui">
    <div class="list" style="overflow-y:auto;width:100px"><button style="width:101px">More</button></div>
    <div style="overflow:auto;width:100px"><button style="width:100px">Fits</button></div>
    <pre style="overflow:auto;width:40px">a long line of code</pre>
    <div style="overflow:hidden;width:100px"><div style="width:110px"></div></div>
  </main>`);
  assert.deepEqual((await page.evaluate(inspectUi)).horizontalScroll, ["div.list:More"]);
  const workshop = await browser.newPage({ viewport: { width: 1502, height: 855 }, deviceScaleFactor: 1.25, serviceWorkers: "block", reducedMotion: "reduce" });
  const fixture = createFixtureController();
  fixture.projects.length = 0;
  fixture.permissions = [];
  fixture.question.answer = { kind: "skip" };
  fixture.agents = {
    agents: [],
    available: [["claude-acp", "Claude Code"], ["codex-acp", "Codex"], ["pi-acp", "Pi"], ...Array.from({ length: 29 }, (_, index) => [`agent-${index}`, `Agent ${index}`])]
      .map(([id, name]) => ({ id, name, version: "1.0.0", state: "not_installed", installable: true, unavailable_reason: null, reason: null })),
  };
  await fixture.install(workshop);
  const frame = readFileSync("../desktop/src-tauri/src/window-frame.js", "utf8");
  const mark = readFileSync("src/assets/goblin-mark.svg", "utf8");
  await workshop.addInitScript(`
    window.actions = [];
    window.__TAURI_INTERNALS__ = { invoke: async (command, { action }) => {
      if (command !== "window_action") throw Error(command);
      window.actions.push(action);
      if (action === "toggle") {
        window.maximized = !window.maximized;
        window.dispatchEvent(new Event("resize"));
      }
      return !!window.maximized;
    }};
    (${frame})("windows", ${JSON.stringify(mark)});
  `);
  await workshop.goto(origin);
  const more = workshop.getByRole("button", { name: /^More agents/ });
  await more.waitFor();
  await workshop.evaluate(() => document.fonts.ready);
  const crew = workshop.locator('[data-feature="sidebar-ceo"]');
  assert.deepEqual((await workshop.evaluate(inspectUi)).horizontalScroll, []);
  assert.equal(await crew.evaluate(row => row.nextElementSibling === null), true);
  assert.equal(await workshop.getByText("Ubuntu setup", { exact: true }).count(), 3);
  const strip = workshop.getByRole("banner", { name: "Code Goblins" });
  const control = (name) => strip.getByRole("button", { name, exact: true });
  const maximize = await control("Maximize").boundingBox();
  assert.deepEqual(maximize, { x: 1502 - 84, y: 4, width: 40, height: 32 }, "the Windows snap target matches the button");
  await control("Workshop").press("Enter");
  await workshop.evaluate(() => window.dispatchEvent(new CustomEvent("goblins-notice", { detail: "Up to date" })));
  await strip.getByText("Up to date").waitFor();
  await strip.dblclick();
  await control("Restore").press("Space");
  await control("Minimize").press("Enter");
  await control("Close window").press("Enter");
  assert.deepEqual(await workshop.evaluate(() => window.actions.filter(action => action !== "state")), ["menu", "drag", "toggle", "toggle", "minimize", "close"]);
  assert.equal(await workshop.evaluate(() => document.querySelector(".ui").getBoundingClientRect().bottom), 855);
  await workshop.getByRole("button", { name: "Install Pi" }).click();
  await workshop.getByText("Unchecked", { exact: true }).waitFor();
  assert.deepEqual(fixture.requests.map(({ path }) => path), ["/v2/agents/pi-acp/install"]);
  await more.click();
  const scroll = workshop.locator('[data-feature="first-run-agents"] button[aria-label^="Install "]').first().locator("../..");
  assert.ok(await scroll.evaluate(element => element.offsetWidth > element.clientWidth && element.scrollHeight > element.clientHeight), "classic scrollbars take up space");
  assert.equal(await scroll.evaluate(element => getComputedStyle(element).scrollbarWidth), "thin");
  assert.deepEqual((await workshop.evaluate(inspectUi)).horizontalScroll, []);
  console.log("Passed UI inspection of images, nested overflow and first run with classic scrollbars");
} finally {
  await browser.close();
}
