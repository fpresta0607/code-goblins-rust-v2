import assert from "node:assert/strict";
import test from "node:test";
import { insertMention, mentionAt } from "./file-mentions.ts";
import { goblinMentionItems, type MentionGoblin } from "./goblin-mentions.ts";

const GOBLINS: readonly MentionGoblin[] = [
  { chatId: "moss-chat", name: "Moss", quest: "Review the login fix", persona: "reviewer" },
  { chatId: "pip-chat", name: "Pip", quest: "Login tests", persona: "builder" },
  { chatId: "pell-chat", name: "Pell", quest: "Pip's flaky retry", persona: "tester" },
];

test("an at sign alone lists every goblin in play, by name with its quest and portrait", () => {
  assert.deepEqual(goblinMentionItems(GOBLINS, ""), [
    { id: "goblin:moss-chat", persona: "reviewer", name: "Moss", detail: "Review the login fix" },
    { id: "goblin:pip-chat", persona: "builder", name: "Pip", detail: "Login tests" },
    { id: "goblin:pell-chat", persona: "tester", name: "Pell", detail: "Pip's flaky retry" },
  ]);
});

const SEARCH_CASES: readonly (readonly [string, string, readonly string[]])[] = [
  ["every name that starts with the search is listed", "p", ["Pip", "Pell"]],
  ["a name that starts with the search comes before a quest that holds it", "pip", ["Pip", "Pell"]],
  ["the search is case blind", "PI", ["Pip", "Pell"]],
  ["a goblin whose quest holds the search follows the named ones", "login", ["Moss", "Pip"]],
  ["a search that matches no goblin lists none", "zzz", []],
];

for (const [name, query, expected] of SEARCH_CASES) {
  test(`goblin mentions: ${name}`, () => {
    assert.deepEqual(
      goblinMentionItems(GOBLINS, query.toLowerCase()).map((item) => item.name),
      expected,
    );
  });
}

test("no goblins in play lists none", () => {
  assert.deepEqual(goblinMentionItems([], ""), []);
});

test("choosing a goblin writes its name exactly as the engine gives it", () => {
  const token = mentionAt("Ask @pi to rerun", 7);
  assert.ok(token);
  assert.deepEqual(insertMention("Ask @pi to rerun", token, "Pip"), { text: "Ask @Pip to rerun", caret: 8 });
});
