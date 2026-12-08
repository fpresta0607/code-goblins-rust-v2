// Renders every loop of the working goblin from the built gallery, for a person to judge the movement.
// For each activity it writes into test-results/goblin:
//   <activity>.gif        the loop at its real timing, night beside light, eight times the stream size
//   <activity>-strip.png  every frame in a row, night above light, to read frame by frame
// Run `npm run build` first: the script serves dist.
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync, inflateSync } from "node:zlib";
import { chromium } from "@playwright/test";

const dist = new URL("../dist/", import.meta.url);
const out = new URL("../test-results/goblin/", import.meta.url);
const SCALE = 8;
const ACTIVITIES = ["thinking", "reading", "running", "searching", "waiting", "done", "failed", "idle"];
const THEMES = ["Night", "Light"];
/** A loop that plays once rests this long on its last frame before the file starts again. */
const REST_MS = 1500;
const GAP = 16;
const GAP_COLOR = [128, 128, 128];

const types = { js: "text/javascript", html: "text/html", css: "text/css", png: "image/png", webp: "image/webp", svg: "image/svg+xml", woff2: "font/woff2" };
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

/** A screenshot as rows of RGB. Chromium writes 8-bit RGB or RGBA without interlace. */
function decodePng(file) {
  let offset = 8;
  let header;
  const data = [];
  while (offset < file.length) {
    const length = file.readUInt32BE(offset);
    const type = file.toString("latin1", offset + 4, offset + 8);
    const body = file.subarray(offset + 8, offset + 8 + length);
    if (type === "IHDR") header = { width: body.readUInt32BE(0), height: body.readUInt32BE(4), depth: body[8], color: body[9], interlace: body[12] };
    if (type === "IDAT") data.push(body);
    offset += length + 12;
  }
  assert.ok(header && header.depth === 8 && header.interlace === 0 && (header.color === 2 || header.color === 6), "an 8-bit RGB or RGBA screenshot");
  const { width, height } = header;
  const channels = header.color === 6 ? 4 : 3;
  const stride = width * channels;
  const raw = inflateSync(Buffer.concat(data));
  const rows = Buffer.alloc(height * stride);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const left = x >= channels ? rows[y * stride + x - channels] : 0;
      const up = y > 0 ? rows[(y - 1) * stride + x] : 0;
      const upLeft = y > 0 && x >= channels ? rows[(y - 1) * stride + x - channels] : 0;
      const estimate = left + up - upLeft;
      const paeth = Math.abs(estimate - left) <= Math.abs(estimate - up) && Math.abs(estimate - left) <= Math.abs(estimate - upLeft) ? left : Math.abs(estimate - up) <= Math.abs(estimate - upLeft) ? up : upLeft;
      const predicted = [0, left, up, (left + up) >> 1, paeth][filter];
      rows[y * stride + x] = (raw[y * (stride + 1) + 1 + x] + predicted) & 255;
    }
  }
  const pixels = Buffer.alloc(width * height * 3);
  for (let index = 0; index < width * height; index++) rows.copy(pixels, index * 3, index * channels, index * channels + 3);
  return { width, height, pixels };
}

function encodePng({ width, height, pixels }) {
  const chunk = (type, body) => {
    const typed = Buffer.concat([Buffer.from(type, "latin1"), body]);
    const framed = Buffer.alloc(typed.length + 8);
    framed.writeUInt32BE(body.length, 0);
    typed.copy(framed, 4);
    framed.writeUInt32BE(crc32(typed), typed.length + 4);
    return framed;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 2, 0, 0, 0], 8);
  const raw = Buffer.alloc(height * (width * 3 + 1));
  for (let y = 0; y < height; y++) pixels.copy(raw, y * (width * 3 + 1) + 1, y * width * 3, (y + 1) * width * 3);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

/** Images side by side in rows, on a grey ground so the edge of each frame shows. */
function tile(rows) {
  const cell = rows[0][0];
  const columns = Math.max(...rows.map((row) => row.length));
  const width = columns * cell.width + (columns + 1) * GAP;
  const height = rows.length * cell.height + (rows.length + 1) * GAP;
  const pixels = Buffer.alloc(width * height * 3);
  for (let index = 0; index < width * height; index++) pixels.set(GAP_COLOR, index * 3);
  rows.forEach((row, rowIndex) => {
    row.forEach((image, columnIndex) => {
      const left = GAP + columnIndex * (cell.width + GAP);
      const top = GAP + rowIndex * (cell.height + GAP);
      for (let y = 0; y < image.height; y++) image.pixels.copy(pixels, ((top + y) * width + left) * 3, y * image.width * 3, (y + 1) * image.width * 3);
    });
  });
  return { width, height, pixels };
}

/** GIF's variable-width LZW over palette indices. */
function lzw(minCodeSize, indices) {
  const clear = 1 << minCodeSize;
  const end = clear + 1;
  const bytes = [];
  let codes = new Map();
  let codeSize = minCodeSize + 1;
  let nextCode = end + 1;
  let bits = 0;
  let bitCount = 0;
  const emit = (code) => {
    bits |= code << bitCount;
    bitCount += codeSize;
    while (bitCount >= 8) {
      bytes.push(bits & 255);
      bits >>>= 8;
      bitCount -= 8;
    }
  };
  emit(clear);
  let prefix = indices[0];
  for (let index = 1; index < indices.length; index++) {
    const key = prefix * 256 + indices[index];
    const known = codes.get(key);
    if (known !== undefined) {
      prefix = known;
      continue;
    }
    emit(prefix);
    if (nextCode === 4096) {
      emit(clear);
      codes = new Map();
      codeSize = minCodeSize + 1;
      nextCode = end + 1;
    } else {
      if (nextCode >= 1 << codeSize) codeSize += 1;
      codes.set(key, nextCode);
      nextCode += 1;
    }
    prefix = indices[index];
  }
  emit(prefix);
  emit(end);
  if (bitCount > 0) bytes.push(bits & 255);
  return bytes;
}

/** An animated GIF that loops for ever. Every image has the same size; delays are in milliseconds. */
function encodeGif(images, delays) {
  const { width, height } = images[0];
  const palette = new Map();
  const indexed = images.map((image) => {
    const indices = new Uint8Array(width * height);
    for (let index = 0; index < indices.length; index++) {
      const color = (image.pixels[index * 3] << 16) | (image.pixels[index * 3 + 1] << 8) | image.pixels[index * 3 + 2];
      if (!palette.has(color)) palette.set(color, palette.size);
      indices[index] = palette.get(color);
    }
    return indices;
  });
  assert.ok(palette.size <= 256, `${palette.size} colors: the frames are not crisp pixels`);
  const tableBits = Math.max(1, Math.ceil(Math.log2(palette.size)));
  const minCodeSize = Math.max(2, tableBits);
  const table = Buffer.alloc(3 * (1 << tableBits));
  for (const [color, index] of palette) table.set([color >> 16, (color >> 8) & 255, color & 255], index * 3);
  const word = (value) => [value & 255, value >> 8];

  const parts = [Buffer.from("GIF89a", "latin1"), Buffer.from([...word(width), ...word(height), 0xf0 | (tableBits - 1), 0, 0]), table];
  parts.push(Buffer.from([0x21, 0xff, 0x0b, ...Buffer.from("NETSCAPE2.0", "latin1"), 3, 1, 0, 0, 0]));
  // A GIF counts in hundredths of a second, so the rounding is carried from frame to frame.
  let elapsed = 0;
  indexed.forEach((indices, frame) => {
    const start = Math.round(elapsed / 10);
    elapsed += delays[frame];
    parts.push(Buffer.from([0x21, 0xf9, 4, 0x04, ...word(Math.round(elapsed / 10) - start), 0, 0]));
    parts.push(Buffer.from([0x2c, 0, 0, 0, 0, ...word(width), ...word(height), 0, minCodeSize]));
    const data = lzw(minCodeSize, indices);
    for (let offset = 0; offset < data.length; offset += 255) {
      const block = data.slice(offset, offset + 255);
      parts.push(Buffer.from([block.length, ...block]));
    }
    parts.push(Buffer.from([0]));
  });
  parts.push(Buffer.from([0x3b]));
  return Buffer.concat(parts);
}

/** Runs in the page: holds the sprite's one animation at a frame, or reports the timing of every frame. */
function loopTiming(sprite) {
  const animations = sprite.querySelector("svg").getAnimations();
  if (animations.length !== 1) return { animations: animations.length };
  const [animation] = animations;
  const timing = animation.effect.getComputedTiming();
  const offsets = animation.effect.getKeyframes().map((keyframe) => keyframe.computedOffset);
  return { animations: 1, duration: timing.duration, iterations: timing.iterations, starts: offsets.slice(0, -1).map((offset) => offset * timing.duration) };
}
async function holdAt(sprite, time) {
  const [animation] = sprite.querySelector("svg").getAnimations();
  animation.pause();
  animation.currentTime = time;
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
}

let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.GOBLINS_TEST_CHROMIUM });
  const page = await browser.newPage({ viewport: { width: 480, height: 400 }, deviceScaleFactor: SCALE });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`http://127.0.0.1:${server.address().port}/#gallery`);
  await page.getByRole("heading", { name: "Gallery" }).waitFor();
  await mkdir(out, { recursive: true });

  const shots = new Map(ACTIVITIES.map((activity) => [activity, { frames: [], delays: [] }]));
  for (const theme of THEMES) {
    await page.getByRole("button", { name: theme, exact: true }).click();
    const loops = page.getByRole("group", { name: "Goblin loops", exact: true });
    for (const activity of ACTIVITIES) {
      const sprite = loops.locator(`[data-activity="${activity}"]:not([data-large])`);
      assert.equal(await sprite.count(), 1, `${activity}: one small goblin in the gallery`);
      const timing = await sprite.evaluate(loopTiming);
      assert.equal(timing.animations, 1, `${activity}: one animation moves the whole goblin`);
      assert.ok(timing.starts.length >= 6 && timing.starts.length <= 10, `${activity}: ${timing.starts.length} frames`);
      const shot = shots.get(activity);
      shot.delays = timing.starts.map((start, frame) => (timing.starts[frame + 1] ?? timing.duration) - start);
      if (timing.iterations === 1) shot.delays[shot.delays.length - 1] += REST_MS;
      const frames = [];
      for (const start of timing.starts) {
        await sprite.evaluate(holdAt, start + 1);
        frames.push(decodePng(await sprite.screenshot()));
      }
      shot.frames.push(frames);
    }
  }

  for (const activity of ACTIVITIES) {
    const { frames, delays } = shots.get(activity);
    const [night, light] = frames;
    const size = night[0].width;
    assert.equal(size, 16 * 2 * SCALE, `${activity}: the stream size at ${SCALE} times scale`);
    await writeFile(new URL(`${activity}-strip.png`, out), encodePng(tile([night, light])));
    await writeFile(
      new URL(`${activity}.gif`, out),
      encodeGif(
        night.map((frame, index) => tile([[frame, light[index]]])),
        delays,
      ),
    );
    console.log(`${activity}: ${night.length} frames, ${Math.round(delays.reduce((total, delay) => total + delay, 0))} ms`);
  }
  assert.deepEqual(errors, []);
  console.log(`Wrote ${ACTIVITIES.length} loops as GIF and as frame strips to ${fileURLToPath(out)}`);
} finally {
  await browser?.close();
  server.close();
  server.closeAllConnections();
}
