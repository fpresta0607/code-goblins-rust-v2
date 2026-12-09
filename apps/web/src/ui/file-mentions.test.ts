import assert from "node:assert/strict";
import test from "node:test";
import { MENTION_LIMIT, hasMentionStart, insertMention, mentionAt, mentionItems } from "./file-mentions.ts";

const TOKEN_CASES: readonly (readonly [string, string, number, string | null])[] = [
  ["an at sign alone opens an empty search", "@", 1, ""],
  ["the text after the at sign is the search", "Look at @src/ma", 15, "src/ma"],
  ["a search is case blind", "@README", 7, "readme"],
  ["an at sign inside a word is an address, not a mention", "mail me@example.com", 19, null],
  ["a finished mention followed by a space is closed", "@src/main.rs ", 13, null],
  ["the caret before the at sign is outside the mention", "Look at @src", 4, null],
  ["a mention on a later line counts", "First line\n@car", 15, "car"],
];

for (const [name, text, caret, expected] of TOKEN_CASES) {
  test(`mention: ${name}`, () => {
    assert.equal(mentionAt(text, caret)?.query ?? null, expected);
  });
}

test("the composer looks for files only once an at sign starts a word", () => {
  assert.equal(hasMentionStart("Look at @src"), true);
  assert.equal(hasMentionStart("@"), true);
  assert.equal(hasMentionStart("mail me@example.com"), false);
  assert.equal(hasMentionStart(""), false);
});

const PATHS = ["Cargo.toml", "README.md", "docs/main-guide.md", "src/auth/session.rs", "src/main.rs"];

test("a file whose name starts with the search comes before one that only contains it", () => {
  assert.deepEqual(
    mentionItems(PATHS, "m").map((item) => item.id),
    ["docs/main-guide.md", "src/main.rs", "Cargo.toml", "README.md"],
  );
  assert.deepEqual(
    mentionItems(PATHS, "ma").map((item) => item.id),
    ["docs/main-guide.md", "src/main.rs"],
  );
  assert.deepEqual(
    mentionItems(PATHS, "rs").map((item) => item.id),
    ["src/auth/session.rs", "src/main.rs"],
  );
  assert.deepEqual(
    mentionItems(PATHS, "md").map((item) => item.id),
    ["README.md", "docs/main-guide.md"],
  );
  assert.deepEqual(
    mentionItems(PATHS, "o").map((item) => item.id),
    ["Cargo.toml", "docs/main-guide.md", "src/auth/session.rs"],
  );
});

test("a search can name a folder", () => {
  assert.deepEqual(
    mentionItems(PATHS, "src/a").map((item) => item.id),
    ["src/auth/session.rs"],
  );
});

test("each file shows its name, with its folder as the detail", () => {
  assert.deepEqual(mentionItems(PATHS, "session"), [{ id: "src/auth/session.rs", icon: "file", name: "session.rs", detail: "src/auth" }]);
  assert.deepEqual(mentionItems(PATHS, "cargo"), [{ id: "Cargo.toml", icon: "file", name: "Cargo.toml", detail: "" }]);
});

test("an empty search lists files up to the limit", () => {
  const many = Array.from({ length: MENTION_LIMIT + 5 }, (_, index) => `file-${index}.txt`);
  assert.equal(mentionItems(many, "").length, MENTION_LIMIT);
  assert.deepEqual(mentionItems([], ""), []);
});

test("choosing a file replaces the search with the mention and puts the caret after it", () => {
  const text = "Look at @src/ma please";
  const token = mentionAt(text, 15);
  assert.ok(token);
  assert.deepEqual(insertMention(text, token, "src/main.rs"), { text: "Look at @src/main.rs please", caret: 20 });
});

test("a mention typed at the end gains a space so the next word starts clean", () => {
  const token = mentionAt("@car", 4);
  assert.ok(token);
  assert.deepEqual(insertMention("@car", token, "Cargo.toml"), { text: "@Cargo.toml ", caret: 12 });
});

test("choosing a file while the caret sits inside a word replaces the whole word", () => {
  const token = mentionAt("@srcmain", 4);
  assert.ok(token);
  assert.deepEqual(insertMention("@srcmain", token, "src/main.rs"), { text: "@src/main.rs ", caret: 13 });
});
