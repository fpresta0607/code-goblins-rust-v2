import test from "node:test";
import assert from "node:assert/strict";
import { providerName } from "./provider-name.ts";

const CASES: readonly (readonly [string, string])[] = [
  ["github", "GitHub"],
  ["open-ai", "OpenAI"],
  ["google_calendar", "Google Calendar"],
  ["browser-tools", "Browser tools"],
  ["atlas_internal", "Atlas internal"],
];

for (const [id, expected] of CASES) {
  test(`a connector that reports ${JSON.stringify(id)} reads as ${expected}`, () => {
    assert.equal(providerName(id), expected);
  });
}
