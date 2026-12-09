import test from "node:test";
import assert from "node:assert/strict";
import { formatAgo, formatDay, formatFinished, formatMoney, formatReset, formatShare, formatSize, formatTokens, joinWords, monthName, monthOf } from "./figure-format.ts";

const NOW = Date.UTC(2026, 11, 8, 12);
const HOUR_MS = 3_600_000;

const MONEY: readonly [number, string][] = [
  [18.4, "$18.40"],
  [50, "$50"],
  [0, "$0"],
  [3.305, "$3.31"],
  [1234.5, "$1,234.50"],
];
for (const [amount, text] of MONEY) {
  test(`formatMoney writes ${amount} dollars as ${text}`, () => assert.equal(formatMoney(amount, "USD"), text));
}

test("formatMoney keeps the currency it is given", () => {
  assert.equal(formatMoney(12, "EUR"), "€12");
});

const SHARES: readonly [number, string][] = [
  [0.62, "62%"],
  [0, "0%"],
  [1, "100%"],
  [1.4, "100%"],
  [-0.2, "0%"],
];
for (const [ratio, text] of SHARES) {
  test(`formatShare writes ${ratio} as ${text}`, () => assert.equal(formatShare(ratio), text));
}

const TOKENS: readonly [number, string][] = [
  [0, "0"],
  [512, "512"],
  [47_000, "47K"],
  [843_000, "843K"],
  [999_600, "1M"],
  [1_000_000, "1M"],
  [1_250_000, "1.3M"],
];
for (const [tokens, text] of TOKENS) {
  test(`formatTokens writes ${tokens} as ${text}`, () => assert.equal(formatTokens(tokens), text));
}

const SIZES: readonly [number, string][] = [
  [0, "0 B"],
  [999, "999 B"],
  [1_000, "1 KB"],
  [310_000_000, "310 MB"],
  [999_600_000, "1 GB"],
  [8_100_000_000, "8.1 GB"],
  [20_000_000_000, "20 GB"],
  [10_600_000_000, "11 GB"],
  [2_500_000_000_000, "2.5 TB"],
];
for (const [bytes, text] of SIZES) {
  test(`formatSize writes ${bytes} bytes as ${text}`, () => assert.equal(formatSize(bytes), text));
}

test("formatReset gives the time today, the weekday this week and the date after that", () => {
  assert.equal(formatReset(NOW + 3 * HOUR_MS, NOW, "UTC"), "3:00 PM");
  assert.equal(formatReset(Date.UTC(2026, 11, 10, 12), NOW, "UTC"), "Thursday");
  assert.equal(formatReset(Date.UTC(2026, 11, 18, 12), NOW, "UTC"), "Dec 18");
});

test("formatDay writes the short month and the day", () => {
  assert.equal(formatDay(Date.UTC(2026, 11, 2, 12), "UTC"), "Dec 2");
});

const FINISHED_AT = Date.UTC(2026, 11, 8, 21, 40);
const FINISHED_CASES: readonly (readonly [string, string])[] = [
  ["en-US", "Dec 8, 2026, 9:40 PM"],
  ["en-GB", "8 Dec 2026, 21:40"],
];

for (const [locale, expected] of FINISHED_CASES) {
  test(`formatFinished writes the date and the time a message finished as a ${locale} reader writes them`, () => {
    assert.equal(formatFinished(FINISHED_AT, locale, "UTC").replace(/\s/g, " "), expected);
  });
}

test("formatFinished puts no dot or bullet between the date and the time", () => {
  assert.doesNotMatch(formatFinished(FINISHED_AT, "en-US", "UTC"), /[·•∙⋅]/);
});

const AGES: readonly [number, string][] = [
  [20_000, "just now"],
  [5 * 60_000, "5 minutes ago"],
  [HOUR_MS, "1 hour ago"],
  [2 * HOUR_MS, "2 hours ago"],
  [49 * HOUR_MS, "2 days ago"],
];
for (const [age, text] of AGES) {
  test(`formatAgo writes ${age} ms back as "${text}"`, () => assert.equal(formatAgo(NOW - age, NOW), text));
}

test("monthName reads the month of a YYYY-MM value", () => {
  assert.equal(monthName("2026-12"), "December");
  assert.equal(monthName("2027-01"), "January");
});

test("monthOf names the month a moment falls in, in the given time zone", () => {
  assert.equal(monthOf(NOW, "UTC"), "2026-12");
  assert.equal(monthOf(Date.UTC(2027, 0, 1, 2), "UTC"), "2027-01");
  assert.equal(monthOf(Date.UTC(2027, 0, 1, 2), "America/New_York"), "2026-12");
});

test("joinWords joins two with and, and more with commas", () => {
  assert.equal(joinWords(["images"]), "images");
  assert.equal(joinWords(["images", "routing"]), "images and routing");
  assert.equal(joinWords(["Goblins", "Codex", "GitHub"]), "Goblins, Codex, and GitHub");
});
