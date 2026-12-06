import assert from "node:assert/strict";
import test from "node:test";
import { Model } from "flexlayout-react";
import { assistantText } from "./chat-text.ts";
import {
  defaultLayout,
  layoutKey,
  newView,
  readLayout,
  serializeLayout,
} from "./workspace-layout.ts";

test("structured final messages replace deltas without including terminal or tool output", () => {
  assert.equal(
    assistantText([
      { kind: "text_delta", text: "Here is the " },
      { kind: "text_delta", text: "change." },
      { kind: "tool_end", text: "arbitrary command output" },
      { kind: "message", text: "Here is the change. Tests passed." },
      { kind: "diagnostic", text: "terminal screen" },
    ]),
    "Here is the change. Tests passed.",
  );
});

test("independent views have distinct identities and project layouts remain separate", () => {
  const a = newView("chat", "one");
  const b = newView("chat", "one");
  assert.notEqual(a.id, b.id);
  assert.equal(a.config.reference_id, undefined);
  assert.notEqual(layoutKey("one"), layoutKey("two"));
  const layout = defaultLayout("one");
  assert.deepEqual(readLayout(serializeLayout(layout), "one"), layout);
  assert.equal(readLayout(serializeLayout(layout), "two"), null);
  assert.equal(readLayout('{"version":1}', "one"), null);
  // FlexLayout emits an empty subLayouts object even when popouts are disabled.
  assert.notEqual(
    readLayout(serializeLayout(Model.fromJson(layout).toJson()), "one"),
    null,
  );
});

test("layout preferences cannot restore foreign views or popout authentication surfaces", () => {
  const layout = defaultLayout("one");
  layout.subLayouts = {
    foreign: {
      layout: { type: "row", children: [] },
      rect: { x: 0, y: 0, width: 100, height: 100 },
      type: "window",
    },
  };
  assert.equal(readLayout(serializeLayout(layout), "one"), null);
  delete layout.subLayouts;
  layout.global = {
    ...layout.global,
    tabEnablePopout: true,
    tabEnableFloat: true,
  };
  const restored = readLayout(serializeLayout(layout), "one");
  assert.equal(restored?.global?.tabEnablePopout, false);
  assert.equal(restored?.global?.tabEnableFloat, false);
  assert.equal(readLayout("[".repeat(300_000), "one"), null);
});
