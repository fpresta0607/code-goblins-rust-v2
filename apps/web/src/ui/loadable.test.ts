import test from "node:test";
import assert from "node:assert/strict";
import { ApiError } from "../client.ts";
import { failureWithStatus, loadableFor, loadableFromError, mapLoadable, ready } from "./loadable.ts";

for (const status of [404, 405, 501]) {
  test(`a ${status} answer means the engine does not serve the data yet`, () => {
    assert.deepEqual(loadableFromError(new ApiError("Request failed", status)), { status: "unavailable" });
  });
}

for (const status of [400, 401, 409, 500, 503]) {
  test(`a ${status} answer is an error the owner can read`, () => {
    assert.deepEqual(loadableFromError(new ApiError("The keychain is locked", status)), { status: "error", message: "The keychain is locked" });
  });
}

test("a failure that is not an error object still gets a readable message", () => {
  assert.deepEqual(loadableFromError("boom"), { status: "error", message: "The request failed." });
  assert.deepEqual(loadableFromError(new Error("")), { status: "error", message: "The request failed." });
});

test("mapLoadable maps ready data and passes every other state through", () => {
  assert.deepEqual(mapLoadable(ready([1, 2, 3]), (items) => items.length), { status: "ready", data: 3 });
  assert.deepEqual(mapLoadable<number[], number>({ status: "loading" }, (items) => items.length), { status: "loading" });
  assert.deepEqual(mapLoadable<number[], number>({ status: "unavailable" }, (items) => items.length), { status: "unavailable" });
});

test("data read for one key is never shown for another, so a reader cannot act on the last quest's state", () => {
  const unavailable = { key: "checks:remember-me", state: { status: "unavailable" } } as const;
  assert.deepEqual(loadableFor(unavailable, "checks:login-fix"), { status: "loading" });
  assert.deepEqual(loadableFor(unavailable, "checks:remember-me"), { status: "unavailable" });
  assert.deepEqual(loadableFor({ key: "plans", state: ready([1]) }, "plans"), ready([1]));
});

const STATUS_CASES: readonly (readonly [string, unknown, string])[] = [
  ["an empty answer keeps the status it already names", new ApiError("Request failed (404).", 404), "Request failed (404)."],
  ["the engine's words gain its status", new ApiError("no such route", 404), "no such route (404)"],
  ["a method the engine does not take", new ApiError("method not allowed", 405), "method not allowed (405)"],
  ["a failure with no status keeps its words", new Error("Failed to fetch"), "Failed to fetch"],
];

for (const [name, error, expected] of STATUS_CASES) {
  test(`a failure reads with its status: ${name}`, () => {
    assert.equal(failureWithStatus(error), expected);
  });
}
