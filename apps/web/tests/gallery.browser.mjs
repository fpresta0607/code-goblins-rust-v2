import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { chromium } from "@playwright/test";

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

function inspectGallery() {
  const root = document.querySelector(".ui");
  const everything = [...root.querySelectorAll("*")];
  const describe = (element) => `${element.tagName.toLowerCase()}.${String(element.className).slice(0, 60)}:${(element.textContent ?? "").trim().slice(0, 30)}`;

  const unnamedButtons = [...root.querySelectorAll("button")]
    .filter((button) => !(button.getAttribute("aria-label") || button.textContent.trim() || button.getAttribute("title")))
    .map(describe);

  const smallText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => parseFloat(getComputedStyle(element).fontSize) < 12)
    .map(describe);

  const smallPixelText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => getComputedStyle(element).fontFamily.includes("Pixelify") && parseFloat(getComputedStyle(element).fontSize) < 18)
    .map(describe);

  const isBox = (element) => {
    if (element.hasAttribute("data-frame")) return true;
    const style = getComputedStyle(element);
    return ["Top", "Right", "Bottom", "Left"].filter((side) => parseFloat(style[`border${side}Width`]) > 0 && style[`border${side}Style`] !== "none" && style[`border${side}Color`] !== "rgba(0, 0, 0, 0)").length >= 3;
  };
  const nestedBorders = everything
    .filter((element) => !element.hasAttribute("data-keycap") && isBox(element))
    .filter((element) => {
      for (let ancestor = element.parentElement; ancestor && ancestor !== root; ancestor = ancestor.parentElement) {
        if (isBox(ancestor)) return true;
      }
      return false;
    })
    .map(describe);

  const clippedText = everything
    .filter((element) => element.children.length === 0 && element.textContent.trim())
    .filter((element) => getComputedStyle(element).overflowX !== "visible" && element.scrollWidth > element.clientWidth + 1)
    .map(describe);

  const brokenImages = [...root.querySelectorAll("img")].filter((image) => !image.complete || image.naturalWidth === 0).map((image) => image.src);

  return { unnamedButtons, smallText, smallPixelText, nestedBorders, clippedText, brokenImages };
}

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
    const found = await page.evaluate(inspectGallery);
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
