import test from "node:test";
import assert from "node:assert/strict";
import { KEYS } from "../gallery/settings-fixtures.ts";
import { SECRET_MASK, keyDetail } from "./secret-mask.ts";

test("the secret mask is a fixed run of one character", () => {
  assert.match(SECRET_MASK, /^\*{8}$/);
});

test("keyDetail names the key, masks it, says when it last changed and what it is used for", () => {
  assert.equal(keyDetail(KEYS[0], "UTC"), "goblins-main ********, changed Dec 3, images and routing");
});

test("keyDetail says a missing key is missing", () => {
  assert.equal(keyDetail(KEYS[1], "UTC"), "no key, voices");
});

test("keyDetail still masks a key the provider gave no name", () => {
  assert.equal(keyDetail({ provider: "p", provider_name: "P", is_set: true, used_for: [] }), "key ********");
});

test("keyDetail shows no part of a key, whatever else the row carries", () => {
  const row = { provider: "p", provider_name: "P", is_set: true, used_for: [], updated_at_ms: Date.UTC(2026, 11, 3, 12), suffix: "4f2a", secret: "example-value" };
  const detail = keyDetail(row, "UTC");
  assert.equal(detail, `key ${SECRET_MASK}, changed Dec 3`);
  assert.ok(!detail.includes("4f2a") && !detail.includes("value"));
});

test("a key that is not set says nothing of when it changed", () => {
  assert.equal(keyDetail({ provider: "p", provider_name: "P", is_set: false, used_for: [], updated_at_ms: Date.UTC(2026, 11, 3, 12) }, "UTC"), "no key");
});
