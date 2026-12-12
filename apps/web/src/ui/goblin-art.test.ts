import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DONE_LOOP_MS, GOBLIN_STATES, PERSONAS, PORTRAIT_ANCHORS, animationKey, playsLoop, portraitKey, portraitPlacement, resolvePersona, stateMarkKind } from "./goblin-art.ts";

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

const ART_SIZE = 192;
const percent = (value: string) => Number(value.replace("%", "")) / 100;

test("every portrait is drawn at one scale, with its ears on one line of the frame and its head centered", () => {
  const widths = new Set(PERSONAS.map((persona) => portraitPlacement(persona).width));
  assert.equal(widths.size, 1);
  const scale = percent([...widths][0]);
  assert.ok(scale > 1 && scale < 1.2, "the head fills the frame without clipping its ears");
  for (const persona of PERSONAS) {
    const placement = portraitPlacement(persona);
    const anchor = PORTRAIT_ANCHORS[persona];
    assert.ok(Math.abs(percent(placement.top) + (scale * anchor.earLine) / ART_SIZE - 0.4) < 0.002, `${persona} ears`);
    assert.ok(Math.abs(percent(placement.left) + (scale * anchor.center) / ART_SIZE - 0.5) < 0.002, `${persona} center`);
  }
});

test("an unknown role is framed exactly as the neutral goblin", () => {
  assert.deepEqual(portraitPlacement("wizard"), portraitPlacement("general"));
});

test("only ordinary idle portraits start at rest", () => {
  assert.equal(playsLoop("idle", false), false);
  assert.equal(playsLoop("idle", true), true);
});

test("playsLoop plays every other state", () => {
  for (const state of GOBLIN_STATES.filter((entry) => entry !== "idle")) {
    assert.equal(playsLoop(state, false), true, state);
  }
});

test("the done duration matches one complete eight-frame WebP for every persona", () => {
  for (const persona of PERSONAS) {
    const image = readFileSync(new URL(animationKey(persona, "done"), import.meta.url));
    const durations = [];
    for (let offset = 12; offset < image.length; ) {
      const size = image.readUInt32LE(offset + 4);
      if (image.toString("ascii", offset, offset + 4) === "ANMF") durations.push(image.readUIntLE(offset + 20, 3));
      offset += 8 + size + (size % 2);
    }
    assert.equal(durations.length, 8, persona);
    assert.equal(durations.reduce((sum, duration) => sum + duration, 0), DONE_LOOP_MS, persona);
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
