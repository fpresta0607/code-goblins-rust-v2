import assert from "node:assert/strict";
import test from "node:test";
import { Actions, Model, TabNode } from "flexlayout-react";
import { assistantText } from "./chat-text.ts";
import {
  defaultLayout,
  layoutKey,
  newView,
  readLayout,
  serializeLayout,
  selectTool,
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

test("a fresh project separates its three tiles and a bound CEO fills the workspace", () => {
  const views: { kind?: string; parent?: string }[] = [];
  Model.fromJson(defaultLayout("one")).visitNodes(node => {
    if (node instanceof TabNode) {
      views.push({ kind: node.getComponent(), parent: node.getParent()?.getId() });
    }
  });
  assert.deepEqual(views.map(view => view.kind), ["chat", "board", "terminal"]);
  assert.equal(new Set(views.map(view => view.parent)).size, 3);
  const ceo = defaultLayout("one", "ceo-conversation");
  assert.equal(ceo.layout.children?.length, 1);
  assert.equal(Model.fromJson(ceo).getActiveTabset()?.getSelectedNode()?.getConfig().reference_id, "ceo-conversation");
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


test("empty tiles keep their identity and placement when selecting a tool", () => {
  const empty = newView("picker", "one");
  const layout = defaultLayout("one");
  const tabset = layout.layout.children?.[0];
  if (tabset?.type !== "tabset" || !tabset.children) throw new Error("expected tabset");
  tabset.children.push(empty);
  const restored = readLayout(serializeLayout(layout), "one");
  assert.ok(restored);
  const model = Model.fromJson(restored);
  const config = selectTool(empty.config, "terminal");
  assert.equal(config.config.view_id, empty.id);
  assert.equal(config.config.project_id, "one");
  assert.equal(config.config.kind, "terminal");
  model.doAction(Actions.updateNodeAttributes(empty.id!, config));
  assert.ok(readLayout(serializeLayout(model.toJson()), "one"));
  assert.throws(() => selectTool(config.config, "chat"));
});

test("Review tile preserves project and raster reference across layout restoration", () => {
  const review = newView("review", "one", "assets/diagram.png");
  const layout = defaultLayout("one");
  const tabset = layout.layout.children?.[0];
  if (tabset?.type !== "tabset" || !tabset.children) throw new Error("expected tabset");
  tabset.children.push(review);
  const restored = readLayout(serializeLayout(layout), "one");
  assert.ok(restored);
  const model = Model.fromJson(restored);
  assert.ok(model.getNodeById(review.id!));
  assert.ok(JSON.stringify(model.toJson()).includes("assets/diagram.png"));
  assert.equal(readLayout(serializeLayout(layout), "two"), null);
  const blank = newView("picker", "one");
  assert.equal(selectTool(blank.config, "review").config.kind, "review");
});
