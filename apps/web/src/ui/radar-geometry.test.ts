import test from "node:test";
import assert from "node:assert/strict";
import { RADAR_CENTER, radarGeometry, radarPoint } from "./radar-geometry.ts";

const AXES = ["coding", "reasoning", "speed", "cost", "context", "tools"];

test("radarPoint puts the first axis straight up and the fourth straight down", () => {
  const top = radarPoint(0, 6, 1);
  assert.ok(Math.abs(top.x - RADAR_CENTER.x) < 1e-9);
  assert.equal(top.y, 46);
  assert.equal(radarPoint(3, 6, 1).y, 210);
});

test("radarPoint at zero is the center", () => {
  assert.deepEqual(radarPoint(2, 6, 0), RADAR_CENTER);
});

test("radarGeometry scales a value by its fraction of the radius", () => {
  const geometry = radarGeometry(AXES, [0.55, 0.8, 0.5, 0.4, 0.4, 0.8], [0.9, 0.5, 0.5, 0.4, 0.5, 0.8]);
  assert.equal(geometry.fit.split(" ")[0], "160.0,54.2");
  assert.equal(geometry.dots.length, 6);
  assert.equal(geometry.rings.length, 3);
  assert.equal(geometry.spokes.length, 6);
});

test("radarGeometry clamps values outside 0 to 1", () => {
  const geometry = radarGeometry(AXES, [2, 2, 2, 2, 2, 2], [-1, -1, -1, -1, -1, -1]);
  assert.equal(geometry.need, geometry.rings[2]);
  assert.equal(geometry.fit, "160.0,128.0 160.0,128.0 160.0,128.0 160.0,128.0 160.0,128.0 160.0,128.0");
});

test("radarGeometry keeps one label per axis outside the outer ring", () => {
  const { labels } = radarGeometry(AXES, [], []);
  assert.deepEqual(labels.map((label) => label.text), AXES);
  assert.ok(labels[0].y < 46);
});
