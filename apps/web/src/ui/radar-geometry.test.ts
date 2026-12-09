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
  assert.equal(geometry.fit?.split(" ")[0], "160.0,54.2");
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

test("radarGeometry draws a model value that is not known as no point and no closed shape", () => {
  const geometry = radarGeometry(AXES, [0.7, 0.7, 0.4, 0.4, 0.6, 0.8], [null, null, null, 0.9, 0.3, 1]);
  assert.equal(geometry.fit, null);
  assert.equal(geometry.dots.length, 3);
  assert.deepEqual(
    geometry.fitRuns.map((run) => run.points.split(" ").length),
    [3],
  );
});

test("radarGeometry joins known values across the first axis and leaves a lone value as its point", () => {
  const geometry = radarGeometry(AXES, [], [0.5, null, 0.5, null, 0.5, 0.5]);
  assert.deepEqual(
    geometry.fitRuns.map((run) => run.points.split(" ").length),
    [3],
  );
  assert.equal(geometry.dots.length, 4);
});

test("radarGeometry names every point and run by its axis, so equal coordinates never share a key", () => {
  const geometry = radarGeometry(AXES, [], [0, null, 0, 0, null, 0]);
  assert.equal(new Set(geometry.dots.map((dot) => `${dot.x},${dot.y}`)).size, 1);
  assert.deepEqual(
    geometry.dots.map((dot) => dot.axis),
    ["coding", "speed", "cost", "tools"],
  );
  assert.equal(new Set(geometry.fitRuns.map((run) => run.points)).size, 1);
  assert.deepEqual(
    geometry.fitRuns.map((run) => run.axis),
    ["speed", "tools"],
  );
});

test("radarGeometry closes the shape only when every value is known", () => {
  assert.equal(radarGeometry(AXES, [], [0.5, 0.5, 0.5, 0.5, 0.5, 0.5]).fitRuns.length, 0);
  assert.equal(radarGeometry(AXES, [], [null, null, null, null, null, null]).fitRuns.length, 0);
});
