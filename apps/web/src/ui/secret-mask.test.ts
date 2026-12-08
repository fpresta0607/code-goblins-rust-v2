import test from "node:test";
import assert from "node:assert/strict";
import { KEYS } from "../gallery/settings-fixtures.ts";
import { SECRET_MASK, keyDetail, maskKey } from "./secret-mask.ts";

test("the secret mask is a fixed run of one character", () => {
  assert.match(SECRET_MASK, /^\*{8}$/);
});

test("maskKey shows the mask and the reported suffix", () => {
  assert.equal(maskKey("4f2a"), "********4f2a");
});

test("maskKey shows only the mask when no suffix is reported", () => {
  assert.equal(maskKey(undefined), SECRET_MASK);
  assert.equal(maskKey(""), SECRET_MASK);
});

test("maskKey never shows more than the last four characters of what it is given", () => {
  const whole = "example-value-that-is-long";
  const masked = maskKey(whole);
  assert.equal(masked, "********long");
  assert.ok(!masked.includes(whole.slice(0, -4)));
});

test("maskKey is the same length for a short suffix as for a whole value", () => {
  assert.equal(maskKey("example-value").length, maskKey("alue").length);
});

test("keyDetail names the key, masks it and says what it is used for", () => {
  assert.equal(keyDetail(KEYS[0]), "goblins-main ********4f2a, images and routing");
});

test("keyDetail says a missing key is missing", () => {
  assert.equal(keyDetail(KEYS[1]), "no key, voices");
});

test("keyDetail still masks a key the provider gave no name", () => {
  assert.equal(keyDetail({ provider: "p", provider_name: "P", is_set: true, used_for: [] }), "key ********");
});
