import test from "node:test";
import assert from "node:assert/strict";
import { pagerTarget, pagerText } from "./card-pager.ts";

test("pagerText counts from one", () => {
  assert.equal(pagerText(0, 4), "1 of 4");
  assert.equal(pagerText(3, 4), "4 of 4");
});

test("pagerTarget steps within the stack", () => {
  assert.equal(pagerTarget(1, 4, 1), 2);
  assert.equal(pagerTarget(1, 4, -1), 0);
});

test("pagerTarget stops at both ends", () => {
  assert.equal(pagerTarget(0, 4, -1), 0);
  assert.equal(pagerTarget(3, 4, 1), 3);
});
