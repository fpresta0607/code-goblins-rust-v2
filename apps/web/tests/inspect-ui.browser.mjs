import assert from "node:assert/strict";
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
  await workshop.goto(origin);
  const more = workshop.getByRole("button", { name: /^More agents/ });
  await more.waitFor();
  await workshop.evaluate(() => document.fonts.ready);
  const crew = workshop.locator('[data-feature="sidebar-ceo"]');
  assert.deepEqual((await workshop.evaluate(inspectUi)).horizontalScroll, []);
  assert.equal(await crew.evaluate(row => row.nextElementSibling === null), true);
  assert.equal(await workshop.getByText("Setup needed", { exact: true }).count(), 3);
  await more.click();
  const scroll = workshop.locator('[data-feature="first-run-agents"] button[aria-label^="Install "]').first().locator("../..");
  assert.ok(await scroll.evaluate(element => element.offsetWidth > element.clientWidth && element.scrollHeight > element.clientHeight), "classic scrollbars take up space");
  assert.equal(await scroll.evaluate(element => getComputedStyle(element).scrollbarWidth), "thin");
  assert.deepEqual((await workshop.evaluate(inspectUi)).horizontalScroll, []);
  console.log("Passed UI inspection of images, nested overflow and first run with classic scrollbars");
} finally {
  await browser.close();
}
