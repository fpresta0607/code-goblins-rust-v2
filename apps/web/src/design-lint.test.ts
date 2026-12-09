import test from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { lintDirectories, lintSource } from "./design-lint.ts";

const rulesFor = (source: string, file = "src/ui/sample.tsx") => lintSource(file, source).map((violation) => violation.rule);

const BAD_SAMPLES: readonly { rule: string; source: string }[] = [
  { rule: "no-details", source: "export const a = <details><summary>More</summary></details>;" },
  { rule: "no-pill", source: 'export const a = <span className="rounded-full px-2">New</span>;' },
  { rule: "no-separator", source: "export const a = <span>Pip · atlas</span>;" },
  { rule: "no-separator", source: "export const a = <span>Pip &middot; atlas</span>;" },
  { rule: "no-separator", source: "export const a = <span>Pip • atlas</span>;" },
  { rule: "no-hex-color", source: 'export const a = <span className="text-[#fff]" style={{ color: "#a1b2c3" }} />;' },
  { rule: "no-arbitrary-value", source: 'export const a = <div className="w-[13px]" />;' },
  { rule: "no-arbitrary-value", source: 'export const a = <div className="[&>svg]:size-4" />;' },
  { rule: "no-em-dash", source: "export const a = 'One \u2014 two';" },
  { rule: "min-font-size", source: 'export const a = <p style={{ fontSize: "11px" }} />;' },
  { rule: "min-font-size", source: "export const a = <p style={{ fontSize: 10 }} />;" },
  { rule: "min-font-size", source: 'export const a = <p className="text-[9px]" />;' },
  { rule: "pixel-font-size", source: 'export const a = <p className="font-display text-sm" />;' },
  { rule: "no-helper-sentence", source: 'export const a = <FactList facts={[{ icon: "shield", text: "Figures come from each provider. Nothing is estimated." }]} />;' },
  { rule: "no-helper-sentence", source: "export const a = <p>Work that has not landed is never cleared.</p>;" },
  { rule: "no-helper-sentence", source: "export const a = { text: 'Keys stay in your keychain.' };" },
];

for (const sample of BAD_SAMPLES) {
  test(`lintSource flags ${sample.rule} in ${JSON.stringify(sample.source.slice(0, 40))}`, () => {
    assert.ok(rulesFor(sample.source).includes(sample.rule), sample.source);
  });
}

const GOOD_SAMPLES: readonly string[] = [
  'export const a = <p className="font-display text-lg text-muted">Quest</p>;',
  'export const a = <a href="#gallery" className="rounded-control bg-tint p-4">Gallery</a>;',
  'export const a = <p style={{ fontSize: 12 }} className="font-body text-xs" />;',
  "export const items = [1, 2, 3]; export const first = items[0];",
  'export const a = <p style={{ width: `${ratio}%` }} className="w-(--measure)" />;',
  'export const a = <StateLine kind="note" text="No projects yet" />;',
  'export const a = <TextButton>Add a folder</TextButton>;',
  'throw new Error("The engine restarted. Reload to reconnect.");',
  'throw new Error("The engine did not answer the request in time.");',
];

for (const source of GOOD_SAMPLES) {
  test(`lintSource accepts ${JSON.stringify(source.slice(0, 48))}`, () => {
    assert.deepEqual(rulesFor(source), []);
  });
}

test("lintSource allows rounded-full only in the radio file and the portrait frame", () => {
  const source = 'export const a = <span className="rounded-full" />;';
  assert.deepEqual(rulesFor(source, "src/ui/radio-option.tsx"), []);
  assert.deepEqual(rulesFor(source, "src/ui/goblin.tsx"), []);
  assert.deepEqual(rulesFor(source, "src/ui/keycap.tsx"), ["no-pill"]);
  assert.deepEqual(rulesFor(source, "src/ui/stage-node.tsx"), ["no-pill"]);
});

const TEACHING_SENTENCE = 'export const text = "Each goblin is one agent at work. Open one to watch its session.";';

test("lintSource lets the one teaching content file hold a sentence", () => {
  assert.deepEqual(rulesFor(TEACHING_SENTENCE, "src/ui/help/help-content.ts"), []);
});

for (const file of ["src/ui/help/help-panel.tsx", "src/shell/tour.tsx", "src/shell/help-content.ts", "src/ui/help/help-content.tsx", "src/ui/cards/setup-ceo-card.tsx"]) {
  test(`lintSource flags a teaching sentence in ${file}`, () => {
    assert.deepEqual(rulesFor(TEACHING_SENTENCE, file), ["no-helper-sentence"]);
  });
}

test("lintSource lets fixture data in the gallery hold sentences", () => {
  assert.deepEqual(rulesFor('export const notes = [{ text: "The checkout test fails about 1 run in 12." }];', "src/gallery/card-fixtures.tsx"), []);
});

test("lintSource reports the line of a violation", () => {
  const [violation] = lintSource("src/ui/sample.tsx", "const a = 1;\nconst b = '#fff';\n");
  assert.equal(violation?.line, 2);
});

test("the UI source tree passes every design rule", () => {
  const root = fileURLToPath(new URL("..", import.meta.url));
  assert.deepEqual(lintDirectories(root, ["src/ui", "src/gallery", "src/shell"]), []);
});
