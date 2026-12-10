import assert from "node:assert/strict";
import test from "node:test";
import { shellCommand, shellStart } from "./shell-command.ts";

const COMMANDS: readonly (readonly [string, string, string | null])[] = [
  ["a draft that opens with an exclamation mark is a command", "!cargo test", "cargo test"],
  ["spaces around the command are dropped", "!  cargo test login  ", "cargo test login"],
  ["a mark after a space is an ordinary message", " !cargo test", null],
  ["the mark alone is a command with nothing to run yet", "!", ""],
  ["a command keeps its own lines", "!cd web\nnpm test", "cd web\nnpm test"],
  ["a mark later in the draft is an ordinary message", "run it now!", null],
  ["a mark on a later line is an ordinary message", "first\n!second", null],
  ["an empty draft is not a command", "", null],
  ["a command keeps a second mark of its own", "!!", "!"],
];

for (const [name, draft, expected] of COMMANDS) {
  test(name, () => {
    assert.equal(shellCommand(draft), expected);
  });
}

test("a command starts one shell in the conversation's folder and nothing else", () => {
  assert.deepEqual(shellStart("terminal-1", "/projects/atlas", "cargo test login"), { id: "terminal-1", cwd: "/projects/atlas", argv: ["bash", "-lc", "cargo test login"] });
});
