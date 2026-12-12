import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";

type WallRecord = { theme: "night" | "light"; scene_sha256: string; veil: string; veil_sha256: string; tokens: Record<string, string> };

const SCENE_BYTES_AT_MOST = 200 * 1024;
const BACKGROUNDS = new URL("./assets/roster/backgrounds/", import.meta.url);
const STYLES = readFileSync(new URL("./styles/app.css", import.meta.url), "utf8");
const TOKENS = readFileSync(new URL("./styles/tokens.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const RECORD: Readonly<Record<string, WallRecord>> = JSON.parse(readFileSync(new URL("walls.json", BACKGROUNDS), "utf8"));
const referenced = [...STYLES.matchAll(/url\("\.\.\/assets\/roster\/backgrounds\/([\w-]+\.(?:webp|png))"\)/g)].map((match) => match[1]);
const referencedScenes = referenced.filter((name) => name.endsWith(".webp"));

const digest = (name: string) => createHash("sha256").update(readFileSync(new URL(name, BACKGROUNDS))).digest("hex");

function tokenValues(theme: WallRecord["theme"]): Map<string, string> {
  const block = (selector: string) => {
    const start = TOKENS.indexOf(`${selector} {`);
    const body = TOKENS.slice(TOKENS.indexOf("{", start) + 1, TOKENS.indexOf("}", start));
    return [...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map((match): [string, string] => [match[1], match[2].trim()]);
  };
  return new Map([...block(":root"), ...(theme === "light" ? block('[data-theme="light"]') : [])]);
}

function resolved(values: Map<string, string>, name: string): string {
  let value = values.get(name);
  while (value?.startsWith("var(")) value = values.get(value.slice(4, -1).trim());
  assert.ok(value, `${name} is defined`);
  return value;
}

for (const mode of ["regular", "working", "afk"]) {
  test(`the ${mode} wall has the original scene and its daylight palette`, () => {
    const original = `workshop-${mode}.webp`;
    const daylight = `workshop-${mode}-light.webp`;
    assert.ok(referencedScenes.includes(original));
    assert.ok(referencedScenes.includes(daylight));
    assert.equal(RECORD[original].theme, "night");
    assert.equal(RECORD[daylight].theme, "light");
    assert.notEqual(digest(daylight), digest(original));
  });
}

for (const name of readdirSync(BACKGROUNDS).filter((file) => file.endsWith(".webp"))) {
  test(`${name} is at most 200 KB`, () => {
    const bytes = statSync(new URL(name, BACKGROUNDS)).size;
    assert.ok(bytes <= SCENE_BYTES_AT_MOST, `${name} is ${Math.round(bytes / 1024)} KB`);
  });
}

for (const name of new Set(referenced)) {
  test(`${name}, which the styles draw, exists`, () => {
    assert.ok(existsSync(new URL(name, BACKGROUNDS)), `${name} is missing`);
  });
}

for (const name of new Set(referencedScenes)) {
  test(`${name} has a veil map made from this picture and the current tokens`, () => {
    const record = RECORD[name];
    assert.ok(record, `walls.json records ${name}; run python apps/web/scripts/make_wall_veils.py`);
    assert.equal(digest(name), record.scene_sha256, `${name} changed after its veil map was made; run python apps/web/scripts/make_wall_veils.py`);
    assert.equal(digest(record.veil), record.veil_sha256, `${record.veil} is the map the script wrote`);
    assert.ok(referenced.includes(record.veil), `the styles lay ${record.veil} over ${name}`);
    const veil = readFileSync(new URL(record.veil, BACKGROUNDS));
    assert.deepEqual([veil.readUInt32BE(16), veil.readUInt32BE(20)], [105, 59], "one mask cell per 16 pixels of the wall");
    const values = tokenValues(record.theme);
    for (const ink of ["text", "muted", "working", "waiting", "danger", "compacting"]) {
      assert.ok(record.tokens[`--color-${ink}`], `the veil accounts for ${ink} text`);
    }
    for (const [token, value] of Object.entries(record.tokens)) assert.equal(resolved(values, token), value, `${token} changed after the veil map was made`);
  });
}
