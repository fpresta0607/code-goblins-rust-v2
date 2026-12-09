import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

type Rgba = { red: number; green: number; blue: number; alpha: number };
type Theme = "night" | "light";
type Use = { foreground: string; background: string; share?: number; over?: string; minimum: number };

const TEXT = 4.5;
const LARGE_TEXT_OR_MARK = 3;
const TOKENS = readFileSync(new URL("./styles/tokens.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const TRANSPARENT: Rgba = { red: 0, green: 0, blue: 0, alpha: 0 };

function block(selector: string): Map<string, string> {
  const start = TOKENS.indexOf(`${selector} {`);
  assert.ok(start >= 0, `tokens.css has a ${selector} block`);
  const body = TOKENS.slice(TOKENS.indexOf("{", start) + 1, TOKENS.indexOf("}", start));
  return new Map([...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map((match) => [match[1], match[2].trim()]));
}

const NIGHT = block(":root");
const THEMES: Readonly<Record<Theme, ReadonlyMap<string, string>>> = { night: NIGHT, light: new Map([...NIGHT, ...block('[data-theme="light"]')]) };

function splitArguments(text: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let current = "";
  for (const character of text) {
    if (character === "," && depth === 0) {
      parts.push(current.trim());
      current = "";
      continue;
    }
    if (character === "(") depth++;
    if (character === ")") depth--;
    current += character;
  }
  return [...parts, current.trim()];
}

function hex(text: string): Rgba {
  const digits = text.slice(1);
  assert.match(digits, /^[0-9a-f]{6}$/i, `${text} is a six-digit hex color`);
  const channel = (index: number) => parseInt(digits.slice(index, index + 2), 16) / 255;
  return { red: channel(0), green: channel(2), blue: channel(4), alpha: 1 };
}

function mix(first: Rgba, firstShare: number, second: Rgba): Rgba {
  const secondShare = 1 - firstShare;
  const alpha = first.alpha * firstShare + second.alpha * secondShare;
  const channel = (name: "red" | "green" | "blue") => (first[name] * first.alpha * firstShare + second[name] * second.alpha * secondShare) / alpha;
  return { red: channel("red"), green: channel("green"), blue: channel("blue"), alpha };
}

function colors(expression: string, theme: Theme): Rgba[] {
  const value = expression.trim();
  const call = /^([\w-]+)\((.*)\)$/s.exec(value);
  if (value === "transparent") return [TRANSPARENT];
  if (value.startsWith("#")) return [hex(value)];
  if (call?.[1] === "var") return colorsOf(call[2], theme);
  if (call?.[1] === "linear-gradient") return splitArguments(call[2]).filter((stop) => !/^\d+deg$/.test(stop)).flatMap((stop) => colors(stop.replace(/\s+\d+%$/, ""), theme));
  if (call?.[1] === "color-mix") {
    const [space, first, second] = splitArguments(call[2]);
    assert.equal(space, "in srgb", `${value} mixes in sRGB`);
    const share = /\s(\d+(?:\.\d+)?)%$/.exec(first);
    assert.ok(share, `${value} gives the first color a share`);
    return [mix(colors(first.slice(0, share.index), theme)[0], Number(share[1]) / 100, colors(second, theme)[0])];
  }
  assert.fail(`${value} is not a color this check reads`);
}

function colorsOf(token: string, theme: Theme): Rgba[] {
  const value = THEMES[theme].get(token);
  assert.ok(value, `${token} is defined for ${theme}`);
  return colors(value, theme);
}

function over(top: Rgba, base: Rgba): Rgba {
  const blend = (name: "red" | "green" | "blue") => top[name] * top.alpha + base[name] * (1 - top.alpha);
  return { red: blend("red"), green: blend("green"), blue: blend("blue"), alpha: 1 };
}

function luminance({ red, green, blue }: Rgba): number {
  const linear = (channel: number) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4);
  return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
}

function contrast(first: Rgba, second: Rgba): number {
  const [lighter, darker] = [luminance(first), luminance(second)].sort((a, b) => b - a);
  return (lighter + 0.05) / (darker + 0.05);
}

const SURFACES = ["--color-canvas", "--color-sunk", "--color-surface", "--wall-tile"] as const;
const everySurface = (foreground: string, minimum: number): Use[] => SURFACES.map((background) => ({ foreground, background, minimum }));

const USES: readonly Use[] = [
  ...everySurface("--color-text", TEXT),
  ...everySurface("--color-muted", TEXT),
  ...everySurface("--color-danger", TEXT),
  ...everySurface("--color-waiting", TEXT),
  ...everySurface("--color-working", TEXT),
  { foreground: "--color-compacting", background: "--color-canvas", minimum: TEXT },
  { foreground: "--color-compacting", background: "--wall-tile", minimum: TEXT },
  { foreground: "--color-on-action", background: "--color-action", minimum: TEXT },
  { foreground: "--color-sunk", background: "--color-waiting", minimum: TEXT },
  ...SURFACES.flatMap((surface) => [
    { foreground: "--color-text", background: "--color-tint", over: surface, minimum: TEXT },
    { foreground: "--color-muted", background: "--color-tint", over: surface, minimum: TEXT },
  ]),
  { foreground: "--color-text", background: "--color-divider", over: "--wall-tile", minimum: TEXT },
  ...everySurface("--color-action", LARGE_TEXT_OR_MARK),
  ...everySurface("--color-focus", LARGE_TEXT_OR_MARK),
  { foreground: "--color-focus", background: "--color-tint", over: "--wall-tile", minimum: LARGE_TEXT_OR_MARK },
  ...everySurface("--color-edge", LARGE_TEXT_OR_MARK),
  ...SURFACES.flatMap((surface) => [0.3, 0.4].map((share) => ({ foreground: "--color-text", background: "--color-waiting", share, over: surface, minimum: TEXT }))),
];

function backgrounds(use: Use, theme: Theme): Rgba[] {
  const own = colorsOf(use.background, theme).map((color) => (use.share === undefined ? color : mix(color, use.share, TRANSPARENT)));
  if (!use.over) return own;
  return colorsOf(use.over, theme).flatMap((base) => own.map((top) => over(top, base)));
}

function lowestRatio(use: Use, theme: Theme): number {
  const [foreground] = colorsOf(use.foreground, theme);
  return Math.min(...backgrounds(use, theme).map((background) => contrast(foreground, background)));
}

test("the contrast math gives the WCAG ratios of known pairs", () => {
  const white = hex("#ffffff");
  const black = hex("#000000");
  assert.equal(contrast(black, white), 21);
  assert.equal(contrast(white, white), 1);
  assert.equal(contrast(hex("#777777"), white).toFixed(2), "4.48");
  assert.deepEqual(mix(white, 0.18, TRANSPARENT), { ...white, alpha: 0.18 });
  assert.deepEqual(over(mix(black, 0.5, TRANSPARENT), white), { red: 0.5, green: 0.5, blue: 0.5, alpha: 1 });
});

test("a tile's surface is never a flat fill, and each stop of its gradient is checked", () => {
  assert.equal(colorsOf("--wall-tile", "night").length, 3);
  assert.equal(colorsOf("--wall-tile", "light").length, 3);
});

for (const theme of ["night", "light"] as const) {
  for (const use of USES) {
    const ratio = lowestRatio(use, theme);
    const pair = `${use.foreground} on ${use.background}${use.share === undefined ? "" : ` at ${use.share * 100}%`}${use.over ? ` over ${use.over}` : ""} in ${theme}`;
    test(`${pair} has a contrast of ${ratio.toFixed(2)}, at least ${use.minimum}`, () => {
      assert.ok(ratio >= use.minimum, `${pair} has a contrast of ${ratio.toFixed(2)}, under ${use.minimum}`);
    });
  }
}
