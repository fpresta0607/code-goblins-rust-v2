import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";
import { chromium } from "@playwright/test";

const BACKGROUNDS = new URL("../src/assets/roster/backgrounds/", import.meta.url);
const RECORD = new URL("drawings.json", BACKGROUNDS);
const SCENES = ["workshop-regular", "workshop-working", "workshop-afk"];
const CELL = { width: 6, height: 9 };
const EDGE_RANK = 0.9;
const QUIET_EDGE = 6;
const FULL_EDGE = 48;
const GLYPHS = [
  [".....", ".....", ".....", ".....", ".....", ".....", "..#.."],
  [".....", ".....", "..#..", ".....", ".....", "..#..", "....."],
  [".....", ".....", ".....", ".###.", ".....", ".....", "....."],
  [".....", ".....", ".###.", ".....", ".###.", ".....", "....."],
  [".....", "..#..", "..#..", "#####", "..#..", "..#..", "....."],
  [".....", "#.#.#", ".###.", "#####", ".###.", "#.#.#", "....."],
  [".#.#.", ".#.#.", "#####", ".#.#.", "#####", ".#.#.", ".#.#."],
  [".###.", "#...#", "#.###", "#.#.#", "#.###", "#....", ".###."],
];

const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");
const scriptDigest = () => digest(readFileSync(new URL(import.meta.url), "utf8").replace(/\r\n/g, "\n"));

async function scenePixels(page, bytes) {
  const decoded = await page.evaluate(async (base64) => {
    const blob = await (await fetch(`data:image/webp;base64,${base64}`)).blob();
    const bitmap = await createImageBitmap(blob, { colorSpaceConversion: "none", premultiplyAlpha: "none" });
    const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d");
    context.drawImage(bitmap, 0, 0);
    const { data } = context.getImageData(0, 0, bitmap.width, bitmap.height);
    let binary = "";
    for (let start = 0; start < data.length; start += 0x8000) binary += String.fromCharCode(...data.subarray(start, start + 0x8000));
    return { width: bitmap.width, height: bitmap.height, base64: btoa(binary) };
  }, bytes.toString("base64"));
  return { width: decoded.width, height: decoded.height, rgba: Buffer.from(decoded.base64, "base64") };
}

function lab(red, green, blue) {
  const linear = (channel) => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = [linear(red), linear(green), linear(blue)];
  const shaped = (value) => (value > 216 / 24389 ? Math.cbrt(value) : (24389 / 27 * value + 16) / 116);
  const x = shaped((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
  const y = shaped(0.2126 * r + 0.7152 * g + 0.0722 * b);
  const z = shaped((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}

function cellTones({ width, height, rgba }) {
  const perceived = new Float64Array(width * height * 3);
  for (let index = 0; index < width * height; index++) perceived.set(lab(rgba[index * 4], rgba[index * 4 + 1], rgba[index * 4 + 2]), index * 3);
  const difference = (first, second) => Math.hypot(perceived[first * 3] - perceived[second * 3], perceived[first * 3 + 1] - perceived[second * 3 + 1], perceived[first * 3 + 2] - perceived[second * 3 + 2]);
  const columns = Math.floor(width / CELL.width);
  const rows = Math.floor(height / CELL.height);
  const left = width - columns * CELL.width;
  const top = height - rows * CELL.height;
  const tones = [];
  for (let row = 0; row < rows; row++) {
    for (let column = 0; column < columns; column++) {
      const edges = [];
      for (let y = top + row * CELL.height; y < top + (row + 1) * CELL.height; y++) {
        for (let x = left + column * CELL.width; x < left + (column + 1) * CELL.width; x++) {
          const across = x > 0 && x < width - 1 ? difference(y * width + x - 1, y * width + x + 1) : 0;
          const down = y > 0 && y < height - 1 ? difference((y - 1) * width + x, (y + 1) * width + x) : 0;
          edges.push(Math.hypot(across, down));
        }
      }
      const edge = edges.sort((first, second) => first - second)[Math.floor(EDGE_RANK * (edges.length - 1))];
      tones.push(Math.min(Math.max((edge - QUIET_EDGE) / (FULL_EDGE - QUIET_EDGE), 0), 1));
    }
  }
  return { columns, rows, left, top, tones };
}

function drawing(width, height, { columns, rows, left, top, tones }) {
  const inked = new Uint8Array(width * height);
  const glyphWidth = GLYPHS[0][0].length;
  const glyphHeight = GLYPHS[0].length;
  for (let row = 0; row < rows; row++) {
    for (let column = 0; column < columns; column++) {
      const level = Math.round(tones[row * columns + column] * GLYPHS.length);
      if (level === 0) continue;
      const glyph = GLYPHS[level - 1];
      const originX = left + column * CELL.width + ((CELL.width - glyphWidth) >> 1);
      const originY = top + row * CELL.height + ((CELL.height - glyphHeight) >> 1);
      for (let y = 0; y < glyphHeight; y++) {
        for (let x = 0; x < glyphWidth; x++) {
          if (glyph[y][x] === "#") inked[(originY + y) * width + originX + x] = 1;
        }
      }
    }
  }
  return inked;
}

function maskPng(width, height, inked) {
  const chunk = (type, data) => {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const check = Buffer.alloc(4);
    check.writeUInt32BE(crc32(Buffer.concat([Buffer.from(type, "latin1"), data])));
    return Buffer.concat([length, Buffer.from(type, "latin1"), data, check]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([1, 3, 0, 0, 0], 8);
  const stride = Math.ceil(width / 8);
  const rows = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (inked[y * width + x]) rows[y * (stride + 1) + 1 + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", header),
    chunk("PLTE", Buffer.alloc(6)),
    chunk("tRNS", Buffer.from([0x00, 0xff])),
    chunk("IDAT", deflateSync(rows, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
try {
  const page = await browser.newPage();
  const record = {};
  for (const name of SCENES) {
    const bytes = readFileSync(new URL(`${name}.webp`, BACKGROUNDS));
    const scene = await scenePixels(page, bytes);
    const png = maskPng(scene.width, scene.height, drawing(scene.width, scene.height, cellTones(scene)));
    writeFileSync(new URL(`${name}-drawing.png`, BACKGROUNDS), png);
    record[`${name}-drawing.png`] = { scene: `${name}.webp`, scene_sha256: digest(bytes), script_sha256: scriptDigest(), drawing_sha256: digest(png) };
  }
  writeFileSync(RECORD, `${JSON.stringify(record, null, 2)}\n`);
} finally {
  await browser.close();
}
