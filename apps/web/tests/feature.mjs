import os from "node:os";
import path from "node:path";
import { chromium } from "@playwright/test";
import { parseFeatureArguments } from "../src/feature-arguments.ts";
import { FEATURES, featureIds } from "../src/feature-map.ts";
import { driveFeature, hasPassed } from "./feature-driver.mjs";

const USAGE = "Usage: node tests/feature.mjs [feature] [--theme night|light] [--width desktop|phone] [--out picture.png]";

const command = parseFeatureArguments(process.argv.slice(2));
if (command.kind === "error") {
  console.error(`${command.message}\n${USAGE}`);
  process.exitCode = 2;
} else if (command.kind === "list") {
  const ids = featureIds();
  const width = Math.max(...ids.map((id) => id.length));
  for (const id of ids) console.log(`${id.padEnd(width)}  ${FEATURES[id].name}`);
} else {
  const { id, theme, width } = command;
  const out = path.resolve(command.out ?? path.join(os.tmpdir(), "goblins-features", `${id}-${theme}-${width}.png`));
  const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
  try {
    const report = await driveFeature(browser, id, { theme, width, out });
    console.log(JSON.stringify(report, null, 2));
    if (!hasPassed(report)) process.exitCode = 1;
  } finally {
    await browser.close();
  }
}
