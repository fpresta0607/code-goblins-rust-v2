import assert from "node:assert/strict";
import test from "node:test";
import { loadA2ui, QUEST_CATALOG } from "./a2ui-message.ts";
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

test("nested data collections are bounded before A2UI schema validation", () => {
  const items = Array.from({ length: 96 }, (_, index) => `Item ${index + 1}`);
  const parsed = loadA2ui(jsonl(start, text, data("/list", { items })), true);
  parsed.dispose();

  assert.throws(
    () => loadA2ui(jsonl(start, text, data("/list", { items: [...items, "Item 97"] })), true),
    /A2UI collection exceeds the limit/,
  );
});
