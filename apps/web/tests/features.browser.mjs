import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import { chromium } from "@playwright/test";
import { FEATURES, featureVisits } from "../src/feature-map.ts";
import { driveFeature, hasPassed } from "./feature-driver.mjs";

const CONCURRENT_VIEWS = 4;
const pictures = process.env.GOBLINS_SCREENSHOT_DIR ?? path.join(os.tmpdir(), "goblins-features");
const visits = featureVisits(FEATURES);
const waiting = [...visits];
const failures = [];
const startedAt = performance.now();
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });

async function walkWaitingViews() {
  for (let visit = waiting.shift(); visit; visit = waiting.shift()) {
    const { id, theme, width } = visit;
    const report = await driveFeature(browser, id, { theme, width, out: path.join(pictures, `${id}-${theme}-${width}.png`) });
    if (!hasPassed(report)) failures.push(report);
  }
}

try {
  await Promise.all(Array.from({ length: CONCURRENT_VIEWS }, walkWaitingViews));
  assert.deepEqual(failures, [], "every feature in the map is reached and passes the design checks");
  const seconds = ((performance.now() - startedAt) / 1000).toFixed(1);
  console.log(`Feature walk passed: ${visits.length} views of ${Object.keys(FEATURES).length} features in both themes at desktop and phone width, in ${seconds}s.`);
} finally {
  await browser.close();
}
