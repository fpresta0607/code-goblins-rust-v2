import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { chromium } from "@playwright/test";

const dist = new URL("../dist/", import.meta.url);
const types = { js: "text/javascript", html: "text/html", webmanifest: "application/manifest+json", css: "text/css", png: "image/png" };
const server = createServer(async (req, res) => {
  const path = new URL(req.url, "http://localhost").pathname.slice(1) || "index.html";
  try {
    const url = new URL(path, dist);
    assert.ok(url.href.startsWith(dist.href));
    const data = await readFile(url);
    res.writeHead(200, { "Content-Type": types[path.split(".").pop()] || "application/octet-stream" });
    res.end(data);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.GOBLINS_TEST_CHROMIUM });
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  const manifest = await page.evaluate(async () => (await fetch(document.querySelector('link[rel="manifest"]').href)).json());
  assert.equal(manifest.start_url, "/");
  assert.equal(manifest.display, "standalone");
  for (const icon of manifest.icons) {
    const size = await page.evaluate(async src => {
      const img = new Image();
      img.src = src;
      await img.decode();
      return `${img.naturalWidth}x${img.naturalHeight}`;
    }, icon.src);
    assert.equal(size, icon.sizes);
  }
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload();
  await page.waitForFunction(() => !!navigator.serviceWorker.controller);
  await context.setOffline(true);
  await page.reload();
  await page.getByRole("heading", {name: "Controller offline"}).waitFor();
  assert.equal(await page.evaluate(() => fetch("/v2/questions").then(() => true, () => false)), false);
  assert.deepEqual(await page.evaluate(() => caches.keys()), []);
  await context.setOffline(false);
  await page.getByRole("link", {name: "Reconnect"}).click();
  await page.waitForSelector("#root");
  console.log("Passed manifest, icon sizes, offline navigation, offline API isolation and reconnect");
} finally {
  await browser?.close();
  server.close();
  server.closeAllConnections();
}
