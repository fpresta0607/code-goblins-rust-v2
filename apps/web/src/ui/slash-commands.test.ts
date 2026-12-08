import test from "node:test";
import assert from "node:assert/strict";
import { commandDraft, slashItems, slashQuery } from "./slash-commands.ts";

const QUERIES: readonly [string, string | null][] = [
  ["/", ""],
  ["/rev", "rev"],
  ["/Review", "review"],
  ["", null],
  ["review", null],
  [" /review", null],
  ["/review the login fix", null],
  ["/review\n", null],
  ["see /usr/bin", null],
];
for (const [draft, query] of QUERIES) {
  test(`the draft ${JSON.stringify(draft)} asks the slash menu for ${JSON.stringify(query)}`, () => {
    assert.equal(slashQuery(draft), query);
  });
}

const REPORTED = [
  { name: "review", description: "Check the current changes", inputHint: "path" },
  { name: "compact", description: "", inputHint: "" },
  { name: "pr-review", description: "", inputHint: "number" },
  { name: "tdd", description: "Write the failing test first", inputHint: "" },
];

test("a bare slash lists every reported command in the order the agent gave", () => {
  assert.deepEqual(
    slashItems(REPORTED, "").map((item) => item.name),
    ["/review", "/compact", "/pr-review", "/tdd"],
  );
});

test("a command is shown with the agent's own words, or its input hint when it gave no description", () => {
  assert.deepEqual(slashItems(REPORTED, ""), [
    { id: "review", icon: "spark", name: "/review", detail: "Check the current changes" },
    { id: "compact", icon: "spark", name: "/compact", detail: "" },
    { id: "pr-review", icon: "spark", name: "/pr-review", detail: "number" },
    { id: "tdd", icon: "spark", name: "/tdd", detail: "Write the failing test first" },
  ]);
});

test("names that start with what was typed come before names that only contain it", () => {
  assert.deepEqual(
    slashItems(REPORTED, "rev").map((item) => item.id),
    ["review", "pr-review"],
  );
});

test("nothing reported, or nothing that matches, lists nothing", () => {
  assert.deepEqual(slashItems([], ""), []);
  assert.deepEqual(slashItems(REPORTED, "zzz"), []);
});

test("picking a command fills the draft with it, ready for its input", () => {
  assert.equal(commandDraft("review"), "/review ");
});
