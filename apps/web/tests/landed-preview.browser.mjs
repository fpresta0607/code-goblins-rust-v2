import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { EventEmitter, once } from "node:events";
import { mkdir } from "node:fs/promises";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "@playwright/test";
import { fixtureFor } from "./feature-driver.mjs";
import { origin } from "./fixture-controller.mjs";

function landingTest() {
  if (process.env.GOBLINS_LANDING_TEST) return process.env.GOBLINS_LANDING_TEST;
  const output = execFileSync("cargo", ["test", "--offline", "--locked", "-p", "goblins-core", "--test", "landing", "--no-run", "--message-format=json"], {
    cwd: resolve(import.meta.dirname, "../../.."),
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  return output.trim().split("\n").map(JSON.parse).find((row) => row.target?.name === "landing" && row.executable).executable;
}

const binary = landingTest();
const worker = spawn(binary, ["--exact", "test_each_site_lists_its_own_goblins", "--nocapture"], {
  env: { GOBLINS_LANDED_PREVIEW: "1" },
  stdio: ["pipe", "pipe", "inherit"],
});
const events = new EventEmitter();
const wait = (event, signal = AbortSignal.timeout(90000)) => once(events, event, { signal }).then(([value]) => value);
const exit = once(worker, "exit");
let sequence = 0;
function command(action, project, fields = {}) {
  const id = String(++sequence);
  const result = wait(id);
  worker.stdin.write(JSON.stringify({ action, project, id, ...fields }) + "\n");
  return result;
}

let connection;
const inputs = [];
function sendFrame() {
  if (!connection.pending || connection.painting) return;
  connection.painting = true;
  connection.ws.send(connection.pending);
  connection.pending = null;
}

const ready = wait("ready", AbortSignal.timeout(240000));
createInterface({ input: worker.stdout }).on("line", (line) => {
  const start = line.indexOf("preview {");
  if (start < 0) return;
  const message = JSON.parse(line.slice(start + "preview ".length));
  if (message.product) events.emit("ready", message);
  else if (message.id) events.emit(message.id, message.result);
  else if (connection && message.notice) {
    if (message.notice.type === "tabs") connection.tabs = message.notice;
    connection.ws.send(JSON.stringify(message.notice));
  } else if (connection && message.frame) {
    connection.pending = Buffer.from(message.frame, "base64");
    sendFrame();
  }
});

const red = [255, 0, 0];
const blue = [0, 0, 255];
const green = [0, 255, 0];
const yellow = [255, 255, 0];
const cyan = [0, 255, 255];
const matches = (pixel, expected) => expected.every((channel, index) => Math.abs(channel - pixel[index]) < 8);
const pixel = (canvas) => canvas.evaluate((node) => [...node.getContext("2d").getImageData(node.width / 2, node.height / 2, 1, 1).data]);

let browser;
async function check() {
  const { product, list, pictures } = await ready;
  console.log("Preview renderer", product);
  const fixture = fixtureFor("browsers");
  fixture.sites = { list, pictures: new Map(list.sites.map((site, index) => [site.picture.sha256, Buffer.from(pictures[index], "base64")])) };
  fixture.browsers.set("studio", {});
  const moss = structuredClone(fixture.chats.find((chat) => chat.id === "pip-chat"));
  Object.assign(moss, { id: "moss-chat", name: "Moss", cwd: "/projects/studio" });
  moss.turns[0].id = "moss-turn";
  moss.usage.turn_id = "moss-turn";
  fixture.chats.push(moss);
  browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, serviceWorkers: "block" });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const tile = page.locator('[data-feature="browser"]');
  const canvas = tile.locator("canvas");
  const cards = tile.locator('[data-feature="browser-sites"]');
  const card = (name) => cards.getByRole("button", { name: new RegExp("^" + name) });
  const site = (project) => list.sites.find((entry) => entry.project_id === project);
  await fixture.install(page);
  await page.routeWebSocket(/\/v2\/browsers\/[^/]+\/ws/, async (ws) => {
    const project = new URL(ws.url()).pathname.split("/")[3];
    assert.equal(connection, undefined);
    connection = { ws, project };
    ws.onMessage(async (data) => {
      const { type, ...fields } = JSON.parse(String(data));
      if (type === "ack") {
        const color = await pixel(canvas);
        if (connection?.ws !== ws) return;
        connection.color = color;
        connection.painting = false;
        events.emit("painted");
        sendFrame();
        return;
      }
      inputs.push({ project, type, ...fields });
      if (type === "pointer") {
        await command("pointer", project, { pointer: fields });
        if (fields.action === "up") events.emit("click");
      } else {
        assert.equal(type, "tab");
        assert.equal(fields.action, "new");
        assert.equal(fields.address, site(project).address);
        await command("new", project, { address: fields.address });
      }
    });
    ws.onClose(async () => {
      connection = undefined;
      await command("detach", project);
      events.emit("detached");
    });
    await command("attach", project);
  });

  async function openTool() {
    await page.getByRole("complementary", { name: "Crew" }).getByRole("button", { name: "Search", exact: true }).click();
    await page.getByRole("region", { name: "New tile", exact: true }).getByRole("button", { name: "Browser", exact: true }).click();
    await tile.getByRole("button", { name: /^Atlas/ }).waitFor();
  }

  async function closeTile() {
    const detached = wait("detached");
    await tile.getByRole("button", { name: "Close tile", exact: true }).click();
    await detached;
  }

  async function painted(project, expected) {
    const deadline = AbortSignal.timeout(15000);
    while (!connection?.color || !matches(connection.color, expected)) await wait("painted", deadline);
    assert.equal(connection.project, project);
    assert.equal(connection.tabs.tabs.length, 1);
    assert.equal(connection.tabs.shown, connection.tabs.tabs[0].id);
    assert.equal(await tile.getByRole("textbox", { name: "Address", exact: true }).inputValue(), site(project).address);
    assert.ok(matches(await pixel(canvas), expected));
  }

  async function land(task, marker, expected, loads) {
    const original = connection;
    const { project, tabs } = original;
    const surface = await canvas.elementHandle();
    const before = inputs.length;
    await command("land", project, { task, marker });
    await painted(project, expected);
    assert.equal(connection, original);
    assert.equal(connection.tabs.shown, tabs.shown);
    assert.ok(await surface.evaluate((node) => node.isConnected));
    assert.equal(inputs.length, before, "no navigation or input during the edit");
    assert.equal(await command("check", project), loads, task + " document loads");
  }

  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await openTool();
  for (const [project, title, goblin, expected] of [["Atlas", "Maple Lane", "Pip", red], ["Studio", "Harbor House", "Moss", blue]]) {
    const button = card(title);
    for (const name of [title, project, goblin]) await button.getByText(name, { exact: true }).waitFor();
    const image = button.locator("[data-picture] img");
    await image.waitFor();
    const color = await image.evaluate(async (node) => {
      await node.decode();
      const context = document.createElement("canvas").getContext("2d");
      context.drawImage(node, 0, 0, 1, 1);
      return [...context.getImageData(0, 0, 1, 1).data];
    });
    assert.ok(matches(color, expected), title + " first image " + color);
  }
  await card("Maple Lane").click();
  await painted("atlas", red);
  const atlas = await command("check", "atlas");
  assert.equal(await command("foreign", "atlas", { address: site("studio").address }), "Only this project's running local sites open here");
  await land("ordinary", "lime", green, atlas + 1);
  const tab = connection.tabs.shown;
  await closeTile();
  const before = inputs.length;
  assert.equal(await command("land", "atlas", { task: "disconnected", marker: "yellow" }), atlas + 2);
  await openTool();
  await tile.getByRole("button", { name: /^Atlas/ }).click();
  await painted("atlas", yellow);
  assert.equal(connection.tabs.shown, tab);
  assert.equal(inputs.length, before);
  assert.equal(await command("check", "atlas"), atlas + 2);
  await land("unchanged", "unchanged", yellow, atlas + 2);
  const clicked = wait("click");
  await canvas.click();
  await clicked;
  await land("interacting", "magenta", yellow, atlas + 2);
  await closeTile();

  await openTool();
  await card("Harbor House").click();
  await painted("studio", blue);
  const studio = await command("check", "studio");
  await land("hot", "cyan", cyan, studio);
  const output = process.env.GOBLINS_SCREENSHOT_DIR;
  if (output) {
    await mkdir(output, { recursive: true });
    await tile.screenshot({ path: join(output, "landed-preview.png") });
  }
  await closeTile();
  assert.deepEqual(errors, []);
  console.log("Landed preview check passed", product, "driver", browser.version());
}

try {
  await Promise.race([check(), exit.then(([code]) => { throw new Error("preview controller stopped early " + code); })]);
  worker.stdin.end(JSON.stringify({ action: "stop", project: "studio" }) + "\n");
  assert.equal((await exit)[0], 0);
} finally {
  if (worker.exitCode === null) worker.kill();
  await browser?.close();
}
