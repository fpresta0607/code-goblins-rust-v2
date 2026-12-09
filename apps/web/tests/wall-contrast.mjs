import { inflateSync } from "node:zlib";

export const TEXT_MINIMUM = 4.5;
export const MARK_MINIMUM = 3;
const LARGE_TEXT_PX = 24;
const HIDDEN_INK_ID = "wall-contrast-hidden-ink";
const GRADIENT_INK = "data-wall-contrast-gradient";
const HIDDEN_INK = `
  .ui *, .ui *::before, .ui *::after { color: transparent !important; -webkit-text-fill-color: transparent !important; text-shadow: none !important; caret-color: transparent !important; text-decoration-color: transparent !important; }
  .ui [data-tile-id]::before { visibility: hidden !important; }
  .ui [${GRADIENT_INK}] { background-image: none !important; }
`;

function decodePng(buffer) {
  const width = buffer.readUInt32BE(16);
  const height = buffer.readUInt32BE(20);
  const [depth, colorType, , , interlace] = buffer.subarray(24, 29);
  if (depth !== 8 || interlace !== 0 || ![2, 6].includes(colorType)) throw new Error(`a screenshot is an 8-bit RGB or RGBA PNG, not depth ${depth} type ${colorType}`);
  const channels = colorType === 6 ? 4 : 3;
  const chunks = [];
  for (let offset = 8; offset < buffer.length; ) {
    const length = buffer.readUInt32BE(offset);
    const type = buffer.toString("latin1", offset + 4, offset + 8);
    if (type === "IDAT") chunks.push(buffer.subarray(offset + 8, offset + 8 + length));
    offset += length + 12;
  }
  const raw = inflateSync(Buffer.concat(chunks));
  const stride = width * channels;
  const pixels = Buffer.alloc(width * height * 3);
  let previous = Buffer.alloc(stride);
  for (let row = 0; row < height; row++) {
    const filter = raw[row * (stride + 1)];
    const line = Buffer.from(raw.subarray(row * (stride + 1) + 1, (row + 1) * (stride + 1)));
    for (let index = 0; index < stride; index++) {
      const left = index >= channels ? line[index - channels] : 0;
      const up = previous[index];
      const corner = index >= channels ? previous[index - channels] : 0;
      const estimate = left + up - corner;
      const [toLeft, toUp, toCorner] = [Math.abs(estimate - left), Math.abs(estimate - up), Math.abs(estimate - corner)];
      const paeth = toLeft <= toUp && toLeft <= toCorner ? left : toUp <= toCorner ? up : corner;
      const predicted = [0, left, up, (left + up) >> 1, paeth][filter];
      line[index] = (line[index] + predicted) & 0xff;
    }
    for (let column = 0; column < width; column++) line.copy(pixels, (row * width + column) * 3, column * channels, column * channels + 3);
    previous = line;
  }
  return { width, height, pixels };
}

const linear = (channel) => {
  const value = channel / 255;
  return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
};
const luminance = ([red, green, blue]) => 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
const contrast = (first, second) => {
  const [lighter, darker] = [luminance(first), luminance(second)].sort((a, b) => b - a);
  return (lighter + 0.05) / (darker + 0.05);
};

function marksInPage({ scopeSelector, largeText, gradientInk }) {
  const scope = document.querySelector(scopeSelector);
  const parse = (value) => {
    const parts = value.match(/[\d.]+/g).map(Number);
    return [parts[0], parts[1], parts[2], parts[3] ?? 1];
  };
  const clipOf = (element) => {
    let box = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    for (let node = element; node && node !== document.body; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (style.overflowX === "visible" && style.overflowY === "visible") continue;
      const edge = node.getBoundingClientRect();
      box = { left: Math.max(box.left, edge.left), top: Math.max(box.top, edge.top), right: Math.min(box.right, edge.right), bottom: Math.min(box.bottom, edge.bottom) };
    }
    return box;
  };
  const opacityOf = (element) => {
    let opacity = 1;
    for (let node = element; node; node = node.parentElement) opacity *= Number(getComputedStyle(node).opacity);
    return opacity;
  };
  const clipped = (rects, clip) =>
    rects
      .map((rect) => ({ left: Math.max(rect.left, clip.left), top: Math.max(rect.top, clip.top), right: Math.min(rect.right, clip.right), bottom: Math.min(rect.bottom, clip.bottom) }))
      .filter((rect) => rect.right - rect.left >= 2 && rect.bottom - rect.top >= 4)
      .map((rect) => [Math.round(rect.left), Math.round(rect.top), Math.round(rect.right), Math.round(rect.bottom)]);
  const isShown = (element) => getComputedStyle(element).visibility === "visible" && !element.closest(":disabled, [aria-disabled='true']");
  const marks = [];
  const walker = document.createTreeWalker(scope, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const element = node.parentElement;
    if (!node.textContent.trim() || !isShown(element) || element.closest("textarea, script, style")) continue;
    const range = document.createRange();
    range.selectNodeContents(node);
    const rects = clipped([...range.getClientRects()], clipOf(element));
    if (rects.length === 0) continue;
    const style = getComputedStyle(element);
    const color = parse(style.color);
    const isClippedGradient = color[3] === 0 && style.backgroundClip.includes("text");
    const inks = isClippedGradient ? style.backgroundImage.match(/rgba?\([^)]+\)/g).map(parse) : [color];
    if (isClippedGradient) element.setAttribute(gradientInk, "");
    const kind = parseFloat(style.fontSize) >= largeText ? "large text" : "text";
    marks.push({ kind, label: node.textContent.trim().slice(0, 40), inks: inks.map((ink) => ink.slice(0, 3)), alpha: (isClippedGradient ? 1 : color[3]) * opacityOf(element), rects });
  }
  for (const icon of scope.querySelectorAll("svg.icon")) {
    if (!isShown(icon)) continue;
    const rects = clipped([icon.getBoundingClientRect()], clipOf(icon));
    if (rects.length === 0) continue;
    const [red, green, blue, alpha] = parse(getComputedStyle(icon).color);
    marks.push({ kind: "mark", label: `icon in ${icon.closest("[aria-label]")?.getAttribute("aria-label") ?? "the stage"}`, inks: [[red, green, blue]], alpha: alpha * opacityOf(icon), rects });
  }
  for (const tile of scope.querySelectorAll("[data-tile-id]")) {
    const line = getComputedStyle(tile, "::before");
    if (line.transform !== "none") continue;
    const edge = tile.getBoundingClientRect();
    const [red, green, blue, alpha] = parse(line.backgroundColor);
    marks.push({ kind: "mark", label: `focus line of ${tile.getAttribute("aria-label")}`, inks: [[red, green, blue]], alpha, rects: [[Math.round(edge.left), Math.round(edge.top), Math.round(edge.right), Math.round(edge.top + parseFloat(line.height))]] });
  }
  return marks;
}

export async function contrastOverWall(page, scopeSelector) {
  const marks = await page.evaluate(marksInPage, { scopeSelector, largeText: LARGE_TEXT_PX, gradientInk: GRADIENT_INK });
  await page.evaluate(({ id, css }) => {
    const style = document.createElement("style");
    style.id = id;
    style.textContent = css;
    document.head.append(style);
  }, { id: HIDDEN_INK_ID, css: HIDDEN_INK });
  await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const { width, pixels } = decodePng(await page.screenshot({ animations: "disabled", caret: "hide" }));
  await page.evaluate(({ id, gradientInk }) => {
    document.getElementById(id).remove();
    for (const element of document.querySelectorAll(`[${gradientInk}]`)) element.removeAttribute(gradientInk);
  }, { id: HIDDEN_INK_ID, gradientInk: GRADIENT_INK });
  return marks.map(({ kind, label, inks, alpha, rects }) => {
    let worst = { ratio: Infinity, at: null, behind: null };
    for (const [left, top, right, bottom] of rects) {
      for (let y = top; y < bottom; y++) {
        for (let x = left; x < right; x++) {
          const offset = (y * width + x) * 3;
          const behind = [pixels[offset], pixels[offset + 1], pixels[offset + 2]];
          const ratio = Math.min(...inks.map((ink) => contrast(ink.map((channel, index) => channel * alpha + behind[index] * (1 - alpha)), behind)));
          if (ratio < worst.ratio) worst = { ratio, at: [x, y], behind };
        }
      }
    }
    return { kind, label, minimum: kind === "text" ? TEXT_MINIMUM : MARK_MINIMUM, ...worst };
  });
}

export const failing = (measured) => measured.filter((mark) => mark.ratio < mark.minimum).map((mark) => `${mark.label}: ${mark.ratio.toFixed(2)} at ${mark.at} over rgb(${mark.behind})`);
