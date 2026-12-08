import test from "node:test";
import assert from "node:assert/strict";
import { GOBLIN_STATES, PERSONAS, animationKey, playsLoop, portraitKey, resolvePersona, stateMarkKind } from "./goblin-art.ts";

test("resolvePersona keeps every roster persona", () => {
  for (const persona of PERSONAS) assert.equal(resolvePersona(persona), persona);
});

test("resolvePersona falls back to the neutral goblin for an unknown role", () => {
  assert.equal(resolvePersona("wizard"), "general");
  assert.equal(resolvePersona(""), "general");
});

test("portraitKey and animationKey point into the roster", () => {
  assert.equal(portraitKey("ceo"), "../assets/roster/portraits/ceo.png");
  assert.equal(animationKey("builder", "working"), "../assets/roster/animations/builder/working.webp");
  assert.equal(animationKey("nobody", "afk"), "../assets/roster/animations/general/afk.webp");
});

test("playsLoop rests idle and done unless the goblin is live", () => {
  assert.equal(playsLoop("idle", false), false);
  assert.equal(playsLoop("done", false), false);
  assert.equal(playsLoop("idle", true), true);
});

test("playsLoop plays every other state", () => {
  for (const state of GOBLIN_STATES.filter((entry) => entry !== "idle" && entry !== "done")) {
    assert.equal(playsLoop(state, false), true, state);
  }
});

test("stateMarkKind maps reported states to one mark", () => {
  assert.equal(stateMarkKind("working"), "pips");
  assert.equal(stateMarkKind("thinking"), "pips");
  assert.equal(stateMarkKind("waiting"), "alert");
  assert.equal(stateMarkKind("done"), "check");
  assert.equal(stateMarkKind("failed"), "failed");
  for (const state of ["idle", "afk", "demon"] as const) assert.equal(stateMarkKind(state), null, state);
});
