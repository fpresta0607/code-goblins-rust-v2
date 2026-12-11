import test from "node:test";
import assert from "node:assert/strict";
import { emptyPanel, type EmptyPanelId, type NextStep, type NextSteps } from "./empty-panels.ts";

const press = () => {};
const EVERY_STEP: NextSteps = Object.fromEntries(
  (["new-quest", "classic-workspace", "add-project", "pick-project", "open-terminal", "new-tab", "open-crew", "set-up-phone", "set-up-ceo", "add-variable", "open-connections"] satisfies NextStep[]).map((step) => [step, press]),
);

const BUTTONS: readonly (readonly [EmptyPanelId, string | undefined])[] = [
  ["crew", "New quest"],
  ["quests", "New quest"],
  ["usage", "New quest"],
  ["connections", "Classic workspace"],
  ["connectors", "Open connections"],
  ["command-center", undefined],
  ["no-file-open", undefined],
  ["no-files", "New quest"],
  ["nothing-open", undefined],
  ["no-changes", undefined],
  ["pull-requests", "Add project"],
  ["merge-train", "New quest"],
  ["issues", "Add project"],
  ["terminals", "Add project"],
  ["pages", "New tab"],
  ["phone", "Set up"],
  ["projects", "Add project"],
  ["project-gone", "Pick project"],
  ["goblin-gone", "Open crew"],
  ["ceo", undefined],
  ["goblin", undefined],
  ["ceo-runner", "Set up"],
  ["keys", undefined],
  ["variables", "Add variable"],
  ["playbooks", undefined],
];
for (const [panel, label] of BUTTONS) {
  test(`an empty ${panel} panel offers ${label ?? "no button"}`, () => {
    const view = emptyPanel(panel, EVERY_STEP);
    assert.equal(view.action?.label, label);
    assert.ok(view.title.length > 0 && !view.title.endsWith("."));
  });
}

test("terminals offer to open one once there is a project to open it in", () => {
  assert.equal(emptyPanel("terminals", { "add-project": undefined, "open-terminal": press }).action?.label, "Open terminal");
});

test("a step nothing can carry out here leaves the button out", () => {
  assert.equal(emptyPanel("projects", { "add-project": undefined }).action, undefined);
  assert.equal(emptyPanel("crew").action, undefined);
});
