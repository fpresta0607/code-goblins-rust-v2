import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { chromium } from "@playwright/test";
import { inspectUi } from "./inspect-ui.mjs";

const dist = new URL("../dist/", import.meta.url);
const types = {
  js: "text/javascript",
  html: "text/html",
  css: "text/css",
  png: "image/png",
  webp: "image/webp",
  svg: "image/svg+xml",
  woff2: "font/woff2",
};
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
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.GOBLINS_TEST_CHROMIUM });
  const page = await browser.newPage({ viewport: { width: 1320, height: 1000 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text());
  });
  await page.goto(`http://127.0.0.1:${server.address().port}/#gallery`);
  await page.getByRole("heading", { name: "Gallery" }).waitFor();
  for (const theme of ["Night", "Light"]) {
    await page.getByRole("button", { name: theme }).click();
    await page.evaluate(() => document.fonts.ready);
    await page.waitForLoadState("networkidle");
    const found = await page.evaluate(inspectUi);
    for (const [rule, offenders] of Object.entries(found)) {
      assert.deepEqual(offenders, [], `${theme}: ${rule}`);
    }
  }
  assert.deepEqual(errors, []);
  console.log("Passed gallery button names, text sizes, border depth, clipped text and images in both themes");
} finally {
  await browser?.close();
  server.close();
  server.closeAllConnections();
}
