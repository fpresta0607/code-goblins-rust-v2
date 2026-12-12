import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { chromium, expect } from "@playwright/test";

import { createFixtureController, origin } from "./fixture-controller.mjs";

const fixture = createFixtureController();
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };
fixture.chats.push({ id: "ceo-chat", title: "Goblin CEO", kind: "claude_code", cwd: "/projects/atlas", model: null, created_at_ms: 1, updated_at_ms: 2, turns: [{ id: "first", session_id: "setup", state: "completed", text: "Ready", created_at_ms: 1, updated_at_ms: 2 }], takeovers: [] });
fixture.ceoFixture = { project_id: "atlas", chat_id: "ceo-chat" };
const root = await mkdtemp(join(tmpdir(), "goblins-drop-"));
const folder = join(root, "src");
const nested = join(folder, "lib");
const notes = join(folder, "notes.txt");
const code = join(nested, "code.txt");
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
try {
  await mkdir(nested, { recursive: true });
  await writeFile(notes, "notes");
  await writeFile(code, "code");
  const page = await browser.newPage({ serviceWorkers: "block", reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await fixture.install(page);
  await page.goto(origin);
  const field = page.getByRole("textbox", { name: "Tell the CEO what to build" });
  await field.focus();
  const rows = page.getByRole("list", { name: "Attachments" }).getByRole("listitem");
  const alert = page.getByRole("alert");
  const session = await page.context().newCDPSession(page);
  const drop = async (files) => {
    const box = await field.boundingBox();
    for (const type of ["dragEnter", "dragOver", "drop"]) {
      await session.send("Input.dispatchDragEvent", {
        type,
        x: box.x + box.width / 2,
        y: box.y + box.height / 2,
        data: { items: [], files, dragOperationsMask: 1 },
      });
    }
  };

  await drop([folder, notes]);
  await expect(alert).toContainText("This browser cannot check folder links");
  assert.equal(fixture.attachmentUploads.length, 0);
  await page.locator('input[type="file"][multiple]').setInputFiles(notes);
  await expect(rows).toHaveText([/^notes\.txt\s*5 B$/]);
  await drop([notes]);
  await expect.poll(() => fixture.attachmentUploads.length).toBe(2);
  await expect(rows).toHaveText([/^notes\.txt\s*5 B$/]);
  await page.getByRole("button", { name: "Remove notes.txt" }).click();

  const link = join(nested, "linked");
  await symlink(root, link, process.platform === "win32" ? "junction" : "dir");
  await drop([folder]);
  await expect(alert).toContainText("This browser cannot check folder links");
  assert.equal(fixture.attachmentUploads.length, 2);
  await rm(link);

  const packet = [];
  for (const [name, path] of [["src/notes.txt", notes], ["src/lib/code.txt", code]]) {
    const bytes = await readFile(path);
    const length = Buffer.alloc(4);
    length.writeUInt32LE(bytes.length);
    packet.push(Buffer.byteLength(name), ...Buffer.from(name), ...length, ...bytes);
  }
  await field.evaluate((target, bytes) => {
    window.__TAURI_INTERNALS__ = {
      async invoke(command, args) {
        if (command !== "take_attachment_drop" || JSON.stringify(args) !== '{"selection":7}') throw new Error("Unexpected drop");
        return Uint8Array.from(bytes).buffer;
      },
    };
    target.dispatchEvent(new CustomEvent("goblins-drop", { detail: 7 }));
  }, packet);
  await expect(rows).toHaveText([/^src\/notes\.txt\s*5 B$/, /^src\/lib\/code\.txt\s*4 B$/]);
  assert.deepEqual(fixture.attachmentUploads.slice(2).map(({ name, text, chat }) => [name, text, chat]).sort(), [
    ["src/lib/code.txt", "code", "ceo-chat"],
    ["src/notes.txt", "notes", "ceo-chat"],
  ]);
  for (const data of [[], packet.slice(0, -1), [...packet, 4, ...Buffer.from("../x"), 1, 0, 0, 0, 1], Array(5).fill(packet).flat()]) {
    await field.evaluate((target, bytes) => {
      window.__TAURI_INTERNALS__.invoke = async () => Uint8Array.from(bytes).buffer;
      target.dispatchEvent(new CustomEvent("goblins-drop", { detail: 8 }));
    }, data);
    await expect(alert).toContainText("selection could not be read");
    assert.equal(fixture.attachmentUploads.length, 4);
  }
  await field.fill("Read these");
  await field.evaluate((target) => {
    window.__TAURI_INTERNALS__.invoke = () => new Promise((resolve, reject) => {
      target.addEventListener("refuse", () => reject("Not added: linked file"), { once: true });
    });
    target.dispatchEvent(new CustomEvent("goblins-drop", { detail: 9 }));
  });
  await expect(page.getByText("Reading files")).toBeVisible();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  await field.dispatchEvent("refuse");
  await expect(alert).toHaveText("Not added: linked file");
  await expect(rows).toHaveCount(2);
  assert.equal(fixture.attachmentUploads.length, 4);
  await page.evaluate(() => {
    window.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command !== "take_attachment_drop" || args.selection !== null) throw new Error("Unexpected picker");
      const name = new TextEncoder().encode("notes:today");
      return Uint8Array.from([name.length, ...name, 1, 0, 0, 0, 65]).buffer;
    };
  });
  page.on("filechooser", () => errors.push("Desktop Attach opened the browser picker"));
  await page.getByRole("button", { name: "Attach", exact: true }).click();
  await expect(rows.last()).toHaveText(/^notes:today\s*1 B$/);
  assert.deepEqual(errors, []);
  console.log("Folder checks passed for browser refusal, file picker, duplicate content and the desktop drop fixture.");
} finally {
  await browser.close();
  await rm(root, { recursive: true, force: true });
}
