import assert from "node:assert/strict";
import { chromium } from "@playwright/test";
import { inspectUi } from "./inspect-ui.mjs";

const builder = "http://localhost/assets/builder.png";
const missing = "http://localhost/assets/missing.png";
const browser = await chromium.launch({ executablePath: process.env.GOBLINS_TEST_CHROMIUM });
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
  console.log("Passed UI inspection of delayed portraits, a missing image and an offscreen lazy image");
} finally {
  await browser.close();
}
