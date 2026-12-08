import test from "node:test";
import assert from "node:assert/strict";
import { parseFeatureArguments, type FeatureCommand } from "./feature-arguments.ts";

test("with no arguments the command lists the features", () => {
  assert.deepEqual(parseFeatureArguments([]), { kind: "list" });
});

const DRIVE_CASES: readonly (readonly [readonly string[], FeatureCommand])[] = [
  [["settings"], { kind: "drive", id: "settings", theme: "night", width: "desktop", out: null }],
  [["settings", "--theme", "light"], { kind: "drive", id: "settings", theme: "light", width: "desktop", out: null }],
  [["--width", "phone", "question-card"], { kind: "drive", id: "question-card", theme: "night", width: "phone", out: null }],
  [
    ["home", "--out", "C:/shots/home.png", "--theme", "light", "--width", "phone"],
    { kind: "drive", id: "home", theme: "light", width: "phone", out: "C:/shots/home.png" },
  ],
];

for (const [argv, expected] of DRIVE_CASES) {
  test(`${JSON.stringify(argv)} drives ${expected.kind === "drive" ? expected.id : ""}`, () => {
    assert.deepEqual(parseFeatureArguments(argv), expected);
  });
}

const ERROR_CASES: readonly (readonly [readonly string[], string])[] = [
  [["quests-tile"], "Unknown feature: quests-tile"],
  [["toString"], "Unknown feature: toString"],
  [["settings", "help"], "Name one feature, not settings and help"],
  [["settings", "--theme", "dusk"], "--theme is night or light, not dusk"],
  [["settings", "--width", "tablet"], "--width is desktop or phone, not tablet"],
  [["settings", "--theme"], "--theme needs a value"],
  [["settings", "--out"], "--out needs a value"],
  [["settings", "--zoom", "2"], "Unknown option: --zoom"],
  [["--theme", "light"], "Name a feature to drive"],
];

for (const [argv, message] of ERROR_CASES) {
  test(`${JSON.stringify(argv)} is refused with ${JSON.stringify(message)}`, () => {
    assert.deepEqual(parseFeatureArguments(argv), { kind: "error", message });
  });
}
