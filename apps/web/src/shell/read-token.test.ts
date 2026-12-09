import assert from "node:assert/strict";
import test from "node:test";
import { toMilliseconds } from "./read-token.ts";

const TIMES: readonly (readonly [string, number])[] = [
  ["2000ms", 2000],
  ["2s", 2000],
  [".18s", 180],
  ["180ms", 180],
  ["0s", 0],
];

for (const [time, milliseconds] of TIMES) {
  test(`a time token written as ${time} is ${milliseconds} milliseconds, however the stylesheet was minified`, () => {
    assert.equal(toMilliseconds(time), milliseconds);
  });
}
