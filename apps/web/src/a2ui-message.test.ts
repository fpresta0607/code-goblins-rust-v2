import assert from "node:assert/strict";
import test from "node:test";
import { drawnSurfaces, loadA2ui, QUEST_CATALOG } from "./a2ui-message.ts";
import { visualParts } from "./visual-schema.ts";

const surfaceId = "verification";
const catalogId = "https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json";
const version = "v0.9.1";
const start = { version, createSurface: { surfaceId, catalogId } };
const components = (...components: object[]) => ({ version, updateComponents: { surfaceId, components } });
const data = (path: string, value: unknown) => ({ version, updateDataModel: { surfaceId, path, value } });
const jsonl = (...messages: object[]) => messages.map(message => JSON.stringify(message)).join("\n");
const text = components({ id: "root", component: "Text", text: { path: "/result" } });

test("official A2UI processor resolves a bounded surface and deletes it by ID", () => {
  const raw = jsonl(start, text, data("/result", "Verification passed"));
  const parsed = loadA2ui(raw, true);
  assert.ok(parsed.model.surfacesMap.has(surfaceId));
  parsed.dispose();
  const afterDeletion = loadA2ui(raw + "\n" + jsonl({ version, deleteSurface: { surfaceId } }), true);
  assert.equal(afterDeletion.model.surfacesMap.size, 0);
  afterDeletion.dispose();
});

test("untrusted catalog, actions, media, unsafe data paths and cyclic graphs are rejected", () => {
  assert.throws(() => loadA2ui(jsonl({ version, createSurface: { surfaceId, catalogId: "https://example.test/catalog" } }), false));
  assert.throws(() => loadA2ui(jsonl(start, components({ id: "root", component: "Text", text: { call: "open" } })), false));
  assert.throws(() => loadA2ui(jsonl(start, components({ id: "root", component: "Image", url: "https://example.test/image" })), false));
  assert.throws(() => loadA2ui(jsonl(start, text, data("/__proto__/secret", "x")), false));
  assert.throws(() => loadA2ui(jsonl(start, components({ id: "root", component: "Column", children: ["root"] })), true));
  assert.throws(() => loadA2ui(jsonl(start, components({ id: "root", component: "TextField", label: "Reply" })), true));
});

test("a streamed partial frame stays inert until a complete dedicated fence arrives", () => {
  const raw = jsonl(start, text, data("/result", "Verification passed"));
  assert.deepEqual(visualParts("\x60\x60\x60a2ui\n" + raw, true), [{ kind: "pending" }]);
  assert.deepEqual(visualParts("\x60\x60\x60a2ui\n" + raw + "\n\x60\x60\x60", false), [{ kind: "a2ui", raw }]);
});

test("custom catalog cannot be activated by an agent without local registration", () => {
  const custom = { version, createSurface: {surfaceId, catalogId: QUEST_CATALOG} };
  assert.throws(() => loadA2ui(jsonl(custom, text), false));
  assert.throws(() => loadA2ui(jsonl(start, components({id:"root", component:"QuestPanel",title:"Quest",child:"body"})), false));
});

const FRAMES: readonly (readonly [string, string, readonly string[]])[] = [
  ["a complete surface", jsonl(start, text, data("/result", "Verification passed")), [surfaceId]],
  ["a surface that was only created", jsonl(start), []],
  ["a surface created again under another name with no root", jsonl(start, text, { version, createSurface: { surfaceId: "second", catalogId } }), [surfaceId]],
  ["a surface that was deleted", jsonl(start, text, { version, deleteSurface: { surfaceId } }), []],
];

for (const [name, raw, drawn] of FRAMES) {
  test(`${name} draws ${drawn.length ? "its root" : "nothing"}`, () => {
    const parsed = loadA2ui(raw, true);
    assert.deepEqual(drawnSurfaces(parsed).map((surface) => surface.id), drawn);
    parsed.dispose();
  });
}

const HOSTILE_SURFACES: readonly (readonly [string, string])[] = [
  ["an HTML component", jsonl(start, components({ id: "root", component: "Html", html: "<img src=x onerror=alert(1)>" }))],
  ["an SVG body", jsonl(start, components({ id: "root", component: "Svg", markup: "<svg onload=alert(1)/>" }))],
  ["a remote picture", jsonl(start, components({ id: "root", component: "Image", url: "https://example.test/shot.png" }))],
  ["a remote video", jsonl(start, components({ id: "root", component: "Video", url: "https://example.test/clip.mp4" }))],
  ["a button that calls back", jsonl(start, components({ id: "root", component: "Button", child: "label", action: { event: { name: "go" } } }, { id: "label", component: "Text", text: "Go" }))],
  ["an input in a read-only surface", jsonl(start, components({ id: "root", component: "TextField", label: "Reply" }))],
  ["a theme of its own", jsonl({ version, createSurface: { surfaceId, catalogId, theme: { primaryColor: "#ff0000" } } }, text)],
  ["a frame larger than the bound", jsonl(start, components({ id: "root", component: "Text", text: "x".repeat(25_000) }))],
  ["a frame that is not JSON", "{not json"],
];

for (const [name, raw] of HOSTILE_SURFACES) {
  test(`${name} is refused before anything is drawn`, () => {
    assert.throws(() => loadA2ui(raw, true));
  });
}

test("markup in a text is kept as the words of the text", () => {
  const parsed = loadA2ui(jsonl(start, components({ id: "root", component: "Text", text: "<img src=x onerror=alert(1)>" })), true);
  assert.equal(drawnSurfaces(parsed).length, 1);
  parsed.dispose();
});

test("nested data collections are bounded before A2UI schema validation", () => {
  const items = Array.from({ length: 96 }, (_, index) => `Item ${index + 1}`);
  const parsed = loadA2ui(jsonl(start, text, data("/list", { items })), true);
  parsed.dispose();

  assert.throws(
    () => loadA2ui(jsonl(start, text, data("/list", { items: [...items, "Item 97"] })), true),
    /A2UI collection exceeds the limit/,
  );
});
