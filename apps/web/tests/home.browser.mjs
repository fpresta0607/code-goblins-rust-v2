// Browser contract test for the classic workspace at #legacy. HTTP/provider
// output and PTY bytes come from the fixture controller; this validates Home,
// not a live provider or a real Herdr daemon.
import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { createFixtureController, origin } from "./fixture-controller.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const errors = [];
const fixture = createFixtureController();
const { requests, frames, projects, sessions, tasks, operations, chats, context, question } = fixture;
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
page.on("pageerror", (error) => errors.push(error.message));
page.on("dialog", (dialog) => dialog.accept());
await fixture.install(page);
const shot = async (name) => {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    });
    await page.screenshot({ path: path.join(output, name), fullPage: true });
  }
};
const addTile = async (name, placement = "New tab") => {
  if (placement === "New tab") {
    await page.getByRole("button", { name: "Add tile", exact: true }).click();
  } else {
    await page.getByRole("button", { name: "Workspace layout", exact: true }).click();
    await page.getByRole("menuitem", { name: placement === "Split right" ? "New tile to the right" : "New tile below", exact: true }).click();
  }
  const picker = page.getByRole("region", { name: "Choose a workspace tile", exact: true });
  await picker.waitFor();
  await picker.getByRole("button", { name, exact: true }).click();
  await picker.waitFor({state: "hidden"});
};
try {
  const setup = createFixtureController();
  setup.catalog.document.harnesses.find((item) => item.protocol === "acp").enabled = true;
  const start = await browser.newPage({ viewport: { width: 390, height: 844 }, reducedMotion: "reduce" });
  await setup.install(start);
  await start.goto(origin + "/#legacy");
  await start.getByRole("status").filter({ hasText: "Connected" }).waitFor();
  const folder = start.getByRole("combobox", { name: "Working folder" });
  const permissions = start.getByRole("combobox", { name: "Chat permissions" });
  const message = start.getByLabel("Message", { exact: true });
  const send = start.getByRole("button", { name: "Send message", exact: true });
  await expect(folder).toHaveValue("atlas");
  await expect(permissions).toHaveValue("project_write");
  await permissions.selectOption("project_readonly");
  await message.fill("Review only");
  await send.click();
  await expect(message).toHaveValue("");
  const first = setup.requests.find((request) => request.path === "/v2/chats");
  assert.equal(first.body.sandbox.mode, "project_readonly");
  assert.deepEqual(setup.modeChoices, []);
  await start.getByRole("button", { name: "Toggle project navigation" }).click();
  await start.getByRole("button", { name: "New chat", exact: true }).click();
  await start.getByLabel("Coding agent").selectOption("acp-fixture");
  await expect(permissions).toHaveValue("supervised");
  await message.fill("Update the report");
  await folder.selectOption("studio");
  await permissions.selectOption("full_access");
  await expect(send).toBeDisabled();
  assert.ok(await start.locator(".chat-messages").evaluate((panel) => panel.scrollWidth <= panel.clientWidth), "the folder and Full access confirmation fit the chat");
  await expect(start.getByRole("checkbox", { name: /Full access/ })).toBeVisible();
  await permissions.selectOption("auto_accept_edits");
  await expect(message).toHaveValue("Update the report");
  assert.ok(await start.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  const queued = start.waitForResponse((response) => response.url().endsWith("/queue") && response.request().method() === "POST", { timeout: 10_000 });
  await send.click();
  assert.ok((await queued).ok());
  await expect(start.getByRole("region", { name: "Chat: Update the report" })).toBeVisible();
  const created = setup.requests.filter((request) => request.path === "/v2/chats").at(-1);
  assert.equal(created.body.project_id, "studio");
  assert.deepEqual(setup.modeChoices, [{ chat_id: created.body.id, mode: "auto_accept_edits" }]);
  assert.deepEqual(setup.requests.filter((request) => request.path.startsWith("/v2/chats/" + created.body.id + "/")).map((request) => request.path.split("/").at(-1)), ["permission-mode", "queue"]);
  await start.getByRole("button", { name: "Toggle project navigation" }).click();
  await start.getByRole("button", { name: "New chat", exact: true }).click();
  await expect(folder).toHaveValue("studio");
  await start.getByLabel("Coding agent").selectOption("acp-fixture");
  await permissions.selectOption("full_access");
  await start.getByRole("checkbox", { name: /Full access/ }).check();
  await message.fill("Keep this draft");
  setup.modeRefusal = "Full access is unavailable while Away";
  const beforeRefusal = setup.requests.filter((request) => request.path.endsWith("/queue")).length;
  await send.click();
  await expect(start.getByText(setup.modeRefusal, { exact: false })).toBeVisible();
  await expect(message).toHaveValue("Keep this draft");
  assert.equal(setup.modeChoices.at(-1).mode, "full_access");
  assert.equal(setup.requests.filter((request) => request.path.endsWith("/queue")).length, beforeRefusal);
  await start.close();

  await page.goto(origin + "/#legacy");
  await page.getByRole("status").filter({ hasText: "Connected" }).waitFor();
  await page.locator(".chat-welcome .goblin-welcome[data-art-pack=classic]").waitFor();
  assert.equal(await page.locator(".flexlayout__tab_button").count(),1,"fresh workspace starts with only chat");
  assert.equal(await page.getByRole("region",{name:"Board",exact:true}).count(),0);
  assert.equal(await page.getByRole("region",{name:"Terminal",exact:true}).count(),0);
  assert.ok(await page.locator(".app-shell.sidebar-collapsed").count(),"fresh Home has no permanent sidebar");
  await shot("goblins-home-start.png");
  await page.getByRole("button",{name:"Toggle project navigation",exact:true}).click();
  // The V1-inspired candidate tour is a read-only, keyboard-operable dialog.
  const beforeTour = requests.filter(request => request.method === "POST").length;
  const tourButton = page.getByRole("button", {name: "What\u0027s New", exact: true});
  await tourButton.click();
  const tour = page.getByRole("dialog", {name: "What\u0027s new in V2", exact: true});
  await tour.getByText("Build your own workspace", {exact: true}).waitFor();
  await tour.getByText(/not a production release/).waitFor();
  await expect(tour.getByRole("button", {name: "Back", exact: true})).toBeDisabled();
  await shot("goblins-home-whats-new.png");
  await page.keyboard.press("ArrowRight");
  await tour.getByText("Meet the live crew", {exact: true}).waitFor();
  await page.keyboard.press("ArrowLeft");
  await tour.getByText("Build your own workspace", {exact: true}).waitFor();
  await page.keyboard.press("Escape");
  await tour.waitFor({state: "hidden"});
  await expect(tourButton).toBeFocused();
  assert.equal(requests.filter(request => request.method === "POST").length, beforeTour);
  // Help is an in-app guide, not a privileged host lifecycle action.
  const help = page.getByRole("dialog", { name: "Help & setup", exact: true });
  const mutationsBeforeHelp = requests.length;
  await page.getByRole("complementary", { name: "Project navigation" })
    .getByRole("button", { name: "Help & setup", exact: true }).click();
  await help.waitFor();
  await help.getByText("Controller connected.", { exact: true }).waitFor();
  assert.equal(await help.locator(".workshop-quest").count(), 5);
  await help.locator(".quest-ready").getByText("Connect to the engine", { exact: true }).waitFor();
  await help.getByText(/1 enabled login profile/).waitFor();
  await help.getByText(/2 active and 1 queued jobs/).waitFor();
  await help.getByLabel("Execution environment",{exact:true}).selectOption("windows");
  await help.getByText(/Confirm your distribution uses version 2/).waitFor();
  await help.getByRole("combobox",{name:"Setup topic",exact:true}).selectOption("SSH host trust");
  await expect(help.getByRole("textbox",{name:"Guide request",exact:true})).toHaveValue(/ssh host trust for Windows/);
  await help.getByLabel("Execution environment",{exact:true}).selectOption("linux");
  await help.getByText(/Redis is optional/).first().waitFor();
  await expect(help.getByRole("textbox",{name:"Guide request",exact:true})).toHaveValue(/ssh host trust for Linux/);
  await shot("goblins-home-setup.png");
  await page.keyboard.press("Escape");
  await help.waitFor({ state: "hidden" });
  assert.equal(requests.length, mutationsBeforeHelp);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  const settings = page.getByRole("dialog", { name: "Settings", exact: true });
  await settings.waitFor();
  await settings.getByText("Redis cache", { exact: true }).waitFor();
  assert.equal(await settings.locator(".workshop-route").count(), 6);
  await settings.getByText("Configured", { exact: true }).waitFor();
  await shot("goblins-home-settings.png");
  await settings.getByLabel("Appearance",{exact:true}).selectOption("minimal");
  assert.equal(await page.locator("html").getAttribute("data-appearance"),"minimal");
  await settings.getByLabel("Appearance",{exact:true}).selectOption("arcade");
  const characterPack=settings.getByLabel("Character pack",{exact:true});
  await expect(characterPack).toHaveValue("classic");
  await characterPack.selectOption("workshop");
  assert.equal(await page.evaluate(()=>localStorage.getItem("goblins.preferences.art-pack.v1")),"workshop");
  await expect(page.locator(".chat-welcome .goblin-welcome")).toHaveAttribute("data-art-pack","workshop");
  await characterPack.selectOption("classic");
  assert.equal(await page.evaluate(()=>localStorage.getItem("goblins.preferences.art-pack.v1")),"classic");
  await expect(page.locator(".chat-welcome .goblin-welcome")).toHaveAttribute("data-art-pack","classic");
  const restore = settings.getByRole("checkbox", { name: /Open CEO conversation on startup/ });
  assert.equal(await restore.isChecked(), true);
  await restore.uncheck();
  assert.equal(await page.evaluate(() => localStorage.getItem("goblins.preferences.ceo-on-start.v1")), "off");
  await restore.check();
  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "hidden" });
  assert.equal(requests.length, mutationsBeforeHelp);

  // The composer menu opens real existing tools; it does not send prompts or
  // imply that local files have been attached to an agent conversation.
  await page.getByRole("button", { name: "Open project tools", exact: true }).click();
  const composerMenu = page.getByRole("menu", { name: "Project tools", exact: true });
  await composerMenu.getByRole("menuitem", { name: "Files", exact: true }).waitFor();
  await composerMenu.getByRole("menuitem", { name: "Connections", exact: true }).waitFor();
  const beforeMenuRequests = requests.filter((request) => request.method === "POST").length;
  await page.keyboard.press("Escape");
  assert.equal(await composerMenu.count(), 0);
  assert.equal(requests.filter((request) => request.method === "POST").length, beforeMenuRequests);
  const beforeSpeech=requests.length;
  await page.getByRole("button",{name:"Speech history",exact:true}).click();
  const speech=page.getByRole("dialog",{name:"Speech history",exact:true});
  await speech.getByText("Check the test suite",{exact:true}).waitFor();
  await speech.getByText("Local speech model is not configured.",{exact:true}).waitFor();
  await shot("goblins-home-speech-history.png");
  await speech.getByRole("button",{name:"Insert",exact:true}).click();
  const draftField = page.getByLabel("Message", {exact:true});
  await expect(draftField).toHaveValue("Check the test suite");
  await expect(draftField).toBeFocused();
  assert.equal(requests.length,beforeSpeech,"history reuse must not send a message");
  await draftField.fill("Keep this draft while browsing files");
  await expect(draftField).toHaveValue("Keep this draft while browsing files");
  await page.getByRole("button", { name: "Open project tools", exact: true }).click();
  await composerMenu.getByRole("menuitem", { name: "Files", exact: true }).click();
  await page.locator(".file-workspace").waitFor();
  assert.equal(await page.getByLabel("Message", { exact: true }).inputValue(), "Keep this draft while browsing files");
  assert.equal(await page.getByLabel("Message", { exact: true }).isVisible(), true);
  assert.equal(requests.filter((request) => request.method === "POST").length, beforeMenuRequests);
  await page.getByRole("button",{name:"diagram.png",exact:true}).click();
  const review = page.getByRole("region",{name:"Image review",exact:true});
  await review.getByRole("img",{name:"diagram.png",exact:true}).waitFor();
  await expect(review.getByRole("img")).toHaveJSProperty("naturalWidth",1);
  await review.getByRole("textbox",{name:"Review note",exact:true}).fill("Make the diagram labels clearer");
  await review.getByRole("button",{name:"Add centered note",exact:true}).click();
  await review.getByRole("button",{name:"Save review to project context",exact:true}).click();
  await review.getByText(/Saved as image-review-/).waitFor();
  const saved = requests.find(r=>r.path==="/v2/projects/atlas/context"&&r.body?.title==="Visual review: diagram.png");
  assert.ok(saved);
  assert.equal(JSON.parse(saved.body.body).marks[0].note,"Make the diagram labels clearer");
  assert.match(JSON.parse(saved.body.body).sha256,/^[a-f0-9]{64}$/);
  await page.getByRole("button", { name: "Open in Review", exact: true }).click();
  const dockedReview = page.getByRole("region", { name: "Review", exact: true });
  await dockedReview.getByRole("img", { name: "diagram.png", exact: true }).waitFor();
  await expect(dockedReview.getByRole("img")).toHaveJSProperty("naturalWidth", 1);
  assert.equal(requests.filter(r => r.path === "/v2/projects/atlas/context" && r.body?.title === "Visual review: diagram.png").length, 1);
  // The workbench is built on demand, not a permanent startup dashboard.
  await addTile("Board");
  await addTile("Terminal","Split below");
  await page.locator(".flexlayout__tab_button").filter({ hasText: "Board" }).first().click();
  await page
    .getByLabel("Message", { exact: true })
    .fill("Review the workspace and suggest the next steps.");
  await page.getByRole("button", { name: "Send message", exact: true }).click();
  await page
    .getByText("The controller and web workspace are connected.", {
      exact: true,
    })
    .waitFor();
  assert.equal(
    await page
      .locator(".markdown")
      .getByText("I checked the project.", { exact: true })
      .count(),
    1,
  );
  await page.getByText("A2UI verification details", { exact: true }).waitFor();
  await page.locator(".goblin-a2ui").getByText("Agent artifact",{exact:true}).first().waitFor();
  const quest = page.getByRole("region",{name:"Workshop quest",exact:true});
  const questTitle = quest.getByRole("heading", { name: "Workshop quest", exact: true });
  await questTitle.waitFor();
  await quest.getByText("Review the reported test evidence.",{exact:true}).waitFor();
  assert.equal(await quest.getByRole("button").count(),0);
  await expect(questTitle).toHaveCSS("font-family", /Pixelify Sans/);
  await expect(questTitle).toHaveCSS("color", "rgb(24, 33, 40)");
  await expect(quest.locator(".goblin-quest-plaque")).toHaveCSS("clip-path", /^polygon/);
  await quest.scrollIntoViewIfNeeded();
  await expect(quest).toBeInViewport({ ratio: 0.95 });
  await shot("goblins-home-a2ui-quest.png");
  const beforeVisualInspection=requests.length;
  const timings=page.getByRole("region",{name:"Verification timings",exact:true});
  const reviewPoint=timings.getByRole("button",{name:"Review: 12 seconds",exact:true});
  await reviewPoint.focus();
  await page.keyboard.press("Enter");
  await expect(reviewPoint).toHaveAttribute("aria-pressed","true");
  await expect(timings.getByRole("status")).toHaveText("Review: 12 seconds");
  const executionMap=page.getByRole("region",{name:"Execution map",exact:true});
  await executionMap.getByRole("button",{name:"Worker",exact:true}).click();
  await expect(executionMap.getByRole("status")).toHaveText("Worker · 1 incoming · 0 outgoing");
  const sketch=page.getByRole("region",{name:"Workflow sketch",exact:true});
  await sketch.getByRole("button",{name:"Zoom drawing",exact:true}).click();
  await expect(sketch.getByRole("region",{name:"Drawing viewport"})).toHaveClass(/is-zoomed/);
  await sketch.getByRole("button",{name:"Reset drawing zoom",exact:true}).click();
  assert.equal(requests.length,beforeVisualInspection,"artifact inspection must not mutate controller state");
  await timings.scrollIntoViewIfNeeded();
  await shot("goblins-home-artifact-inspection.png");
  const widget = page.getByRole("region", { name: "Verification summary", exact: true });
  await widget.getByText("203", { exact: true }).waitFor();
  await widget.getByRole("button", { name: "Schema" }).click();
  await widget.locator("pre").waitFor();
  const choice = page.getByRole("region", { name: "Choose next step", exact: true });
  const beforeChoice = requests.filter(r => r.method === "POST").length;
  await choice.getByRole("button", {name:"Inspect the diff", exact:true}).click();
  assert.equal(await page.getByLabel("Message",{exact:true}).inputValue(),"Inspect the diff");
  assert.equal(requests.filter(r => r.method === "POST").length,beforeChoice);
  await page.getByLabel("Message",{exact:true}).fill("");
  assert.deepEqual(
    requests.find((r) => r.path === "/v2/chats").body.selection,
    { mode: "explicit", profile_id: "claude-code" },
  );
  assert.equal(
    requests.find((r) => r.path === "/v2/chats").body.executable,
    undefined,
  );
  await page
    .getByLabel("Terminal session", { exact: true })
    .selectOption("api-cleanup");
  await page.getByText("Live terminal", { exact: true }).waitFor();
  assert.ok(
    frames.some(
      (frame) => frame.type === "attached" && !frame.url.includes("ticket"),
    ),
  );
  assert.equal(
    requests.find((request) => request.path.endsWith("/terminal/ticket")).body
      .observe,
    false,
  );
  await page.locator(".xterm-helper-textarea").focus();
  await page.keyboard.type("pwd");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(120);
  assert.ok(frames.some((frame) => frame.type === "credit" && frame.bytes > 0));
  assert.ok(
    frames.some((frame) => frame.type === "input" && frame.data.includes("p")),
  );
  await shot("goblins-home-desktop.png");
  const selectedKey = page.locator(".flexlayout__tab_button--selected").first();
  assert.ok(await selectedKey.isVisible());
  const keyStyle = await selectedKey.evaluate(node => {
    const css = getComputedStyle(node);
    return {background:css.backgroundImage,shadow:css.boxShadow,border:css.borderTopLeftRadius};
  });
  assert.equal(keyStyle.background,"none","active dock uses quiet IDE chrome");
  assert.equal(keyStyle.shadow,"none","no raised tab banner");
  assert.equal(keyStyle.border,"5px");
  await shot("goblins-home-quiet-dock.png");
  if (output) {
    const measurements = await page.evaluate(() => {
      const rect = (selector) => {
        const box = (
          typeof selector === "string"
            ? document.querySelector(selector)
            : selector
        )?.getBoundingClientRect();
        if (!box) throw new Error(`Missing measured region: ${selector}`);
        return {
          x: (box.x / innerWidth) * 100,
          y: (box.y / innerHeight) * 100,
          w: (box.width / innerWidth) * 100,
          h: (box.height / innerHeight) * 100,
        };
      };
      return {
        width: innerWidth,
        height: innerHeight,
        chat: rect(".chat-pane"),
        tools: rect('section[aria-label="Board"]'),
        navigation: rect(".recent-chats button"),
        composer: rect(".chat-compose"),
        brand: rect(".brand"),
        new_chat: rect(".sidebar-new-chat"),
        agent: rect(".message-author"),
      };
    });
    await writeFile(
      path.join(output, "desktop-measurements.json"),
      JSON.stringify(measurements, null, 2),
    );
  }
  if (process.env.GOBLINS_CAPTURE_ONLY === "1") {
    await browser.close();
    process.exit(0);
  }

  sessions[0].unresolved_operations = [
    { operation_id: "uncertain-input", kind: "send", state: "uncertain" },
  ];
  await page
    .getByRole("button", { name: "Refresh board", exact: true })
    .click();
  await page.getByText("Observe only", { exact: true }).waitFor();
  const beforeObservedInput = frames.filter(
    (frame) => frame.type === "input",
  ).length;
  await page.locator(".xterm-helper-textarea").focus();
  await page.keyboard.type("must not send");
  assert.equal(
    frames.filter((frame) => frame.type === "input").length,
    beforeObservedInput,
  );
  assert.equal(
    requests
      .filter((request) => request.path.endsWith("/terminal/ticket"))
      .at(-1).body.observe,
    true,
  );
  await page
    .getByRole("button", { name: "Acknowledge after inspection", exact: true })
    .click();
  await page.getByText("Live terminal", { exact: true }).waitFor();

  const board = page.getByRole("region", { name: "Board", exact: true });
  await board.getByRole("button", { name: "New task", exact: true }).click();
  await board.getByText(/A login made outside Goblins is not visible there/).waitFor();
  await board.getByLabel("Task title", { exact: true }).fill("Build settings");
  await board
    .getByLabel("Task instruction", { exact: true })
    .fill("Implement settings with tests and independent review.");
  await board.getByLabel("Task worker").selectOption("claude-code");
  await board.getByLabel("Task reviewer").selectOption("codex");
  await board.getByLabel("Verification program").fill("just");
  await board.getByLabel("Verification arguments, one per line").fill("verify");
  await board.locator("summary").filter({hasText: "Base, models & skills"}).click();
  const mandatory = board.getByRole("checkbox", {name: /project-check/});
  await expect(mandatory).toBeChecked();
  await expect(mandatory).toBeDisabled();
  await board.getByRole("checkbox", {name: /atlas-conventions/}).check();

  await board
    .getByRole("button", { name: "Start development task", exact: true })
    .click();
  await board.getByText("Build settings", { exact: true }).waitFor();
  const submittedTask = requests.find(
    (request) => request.path === "/v2/tasks",
  ).body;
  assert.deepEqual(submittedTask.repair_budget, { per_signature: 3, total: 3 });
  assert.deepEqual(submittedTask.gate.argv, ["just", "verify"]);
  assert.deepEqual(submittedTask.skills, ["atlas-conventions"]);
  assert.deepEqual(submittedTask.reviewer.selection, {
    mode: "explicit",
    profile_id: "codex",
  });
  assert.equal(submittedTask.worker.executable, undefined);
  assert.equal(submittedTask.reviewer.sandbox, undefined);
  await shot("goblins-home-task.png");
  tasks[0].state = "needs_attention";
  await page
    .getByRole("button", { name: "Refresh board", exact: true })
    .click();
  await board.getByText("Resume after inspection", { exact: true }).click();
  await board
    .getByRole("button", { name: "Resume verification", exact: true })
    .click();
  await board.getByText("Verifying", { exact: true }).waitFor();
  assert.deepEqual(
    requests.filter((request) => request.path.endsWith("/resume")).at(-1).body,
    {
      reset_repair_budget: false,
    },
  );
  tasks[0].state = "needs_attention";
  await page
    .getByRole("button", { name: "Refresh board", exact: true })
    .click();
  await board.getByText("Resume after inspection", { exact: true }).click();
  await board
    .getByLabel("Repair instruction (optional)")
    .fill("Handle the new settings validation case.");
  await board
    .getByLabel("Renew the repair budget and retain its history")
    .check();
  await board
    .getByRole("button", { name: "Resume with repair", exact: true })
    .click();
  await board.getByText("Repairing", { exact: true }).waitFor();
  assert.deepEqual(
    requests.filter((request) => request.path.endsWith("/resume")).at(-1).body,
    {
      instruction: "Handle the new settings validation case.",
      reset_repair_budget: true,
    },
  );
  await board.getByRole("button", { name: "Cancel task", exact: true }).click();
  await board
    .getByRole("button", { name: "Clean up worktree", exact: true })
    .click();
  await board.getByText("Worktree removed", { exact: true }).waitFor();

  const beforeResize = await page.evaluate(() =>
    localStorage.getItem("goblins.workspace.layout.v2.atlas"),
  );
  const splitter = page.locator(".flexlayout__splitter").first();
  const splitBox = await splitter.boundingBox();
  assert.ok(splitBox);
  await page.mouse.move(
    splitBox.x + splitBox.width / 2,
    splitBox.y + splitBox.height / 2,
  );
  await page.mouse.down();
  await page.mouse.move(
    splitBox.x + splitBox.width / 2 + 55,
    splitBox.y + splitBox.height / 2,
    { steps: 8 },
  );
  await page.mouse.up();
  assert.notEqual(
    await page.evaluate(() =>
      localStorage.getItem("goblins.workspace.layout.v2.atlas"),
    ),
    beforeResize,
  );

  await addTile("Chat", "Split right");
  const newChat = page.getByRole("region", { name: "New chat", exact: true });
  await newChat
    .getByLabel("Message", { exact: true })
    .fill("A separate conversation draft");
  const chatTabs = page.getByRole("tab", { name: "Chat", exact: true });
  const splitChatId = await chatTabs.last().getAttribute("id");
  assert.ok(splitChatId);
  const splitChatTab = page.locator(`[id="${splitChatId}"]`);
  const splitTabset = page.locator(".flexlayout__tabset").filter({ has: splitChatTab });
  const boardTab = page.getByRole("tab", { name: "Board", exact: true });
  await expect(boardTab).toBeVisible();
  await splitTabset.getByRole("button", { name: "Maximize tabset", exact: true }).click();
  await expect(boardTab).toBeHidden();
  await expect(newChat.getByLabel("Message", { exact: true })).toHaveValue("A separate conversation draft");
  await splitTabset.getByRole("button", { name: "Restore tabset", exact: true }).click();
  await expect(boardTab).toBeVisible();

  const originalTabset = page.locator(".flexlayout__tabset").filter({ has: boardTab });
  await expect(originalTabset.locator(splitChatTab)).toHaveCount(0);
  await boardTab.click();
  const sourceBox = await splitChatTab.boundingBox();
  const destinationBox = await board.boundingBox();
  assert.ok(sourceBox && destinationBox);
  const destinationX = destinationBox.x + destinationBox.width / 2;
  const destinationY = destinationBox.y + destinationBox.height / 2;
  await page.mouse.move(sourceBox.x + sourceBox.width / 2, sourceBox.y + sourceBox.height / 2);
  await page.mouse.down();
  await page.mouse.move(destinationX, destinationY, { steps: 16 });
  await page.mouse.move(destinationX + 2, destinationY);
  await page.mouse.up();
  await expect(originalTabset.locator(splitChatTab)).toHaveCount(1);
  await splitChatTab.click();
  await expect(newChat.getByLabel("Message", { exact: true })).toHaveValue("A separate conversation draft");

  await page.locator(".sidebar-project-settings > summary").click();
  await page.getByRole("button", { name: "Studio", exact: true }).click();
  await page.getByRole("button", { name: "Atlas", exact: true }).click();
  assert.equal(
    await page
      .getByRole("region", { name: "New chat", exact: true })
      .getByLabel("Message", { exact: true })
      .inputValue(),
    "A separate conversation draft",
  );
  const viewCount = await page.locator(".flexlayout__tab_button").count();
  assert.ok(viewCount >= 6);
  await page.reload();
  await page.getByRole("status").filter({ hasText: "Connected" }).waitFor();
  await expect(page.locator(".flexlayout__tab_button")).toHaveCount(viewCount);
  assert.equal(requests.filter((r) => r.path.endsWith("/kill")).length, 0);

  await addTile("Context");
  const contextPane = page.getByRole("region", {
    name: "Context",
    exact: true,
  });
  await contextPane.getByLabel("Title", { exact: true }).fill("Release notes");
  await contextPane
    .getByLabel("Context", { exact: true })
    .fill("Use the verification receipt before shipping.");
  await contextPane.getByRole("button", { name: "Save context" }).click();
  await page.getByText("Project context saved.", { exact: true }).waitFor();
  assert.ok(context.some((entry) => entry.title === "Release notes"));
  await addTile("Verification");
  const verify = page.getByRole("region", {
    name: "Verification",
    exact: true,
  });
  await verify.getByLabel("Check program").fill("cargo");
  await verify.getByLabel("Arguments, one per line").fill("test");
  await verify
    .getByRole("button", { name: "Run verification", exact: true })
    .click();
  await verify
    .locator("summary")
    .filter({ hasText: "Commit & merge controls" })
    .click();
  await verify.getByLabel("Branch", { exact: true }).fill("goblins/workspace");
  await verify
    .getByLabel("Commit message", { exact: true })
    .fill("Build the workspace");
  await verify
    .getByRole("button", { name: "Stage and commit", exact: true })
    .click();
  await verify
    .getByRole("button", { name: "Verify committed changes", exact: true })
    .click();
  await verify.locator(".gate-card .status-passed").waitFor();
  assert.equal(
    requests.find((request) => request.path.endsWith("/commit")).body
      .expected_fingerprint,
    "fixture-tree",
  );
  await verify
    .getByRole("button", { name: "Create draft PR", exact: true })
    .click();
  await verify.getByLabel("Title", { exact: true }).fill("Workspace changes");
  await verify
    .getByRole("button", { name: "Push and create draft PR", exact: true })
    .click();
  await verify.getByRole("link", { name: "Open draft pull request" }).waitFor();
  assert.equal(requests.find((r) => r.path.endsWith("/ship")).body.draft, true);
  await verify.getByLabel("Mark the draft PR ready for review").check();
  await verify
    .getByRole("button", { name: "Request merge", exact: true })
    .click();
  await verify.locator(".status-merged").waitFor();
  const mergeRequest = requests.find((request) =>
    request.path.endsWith("/merge"),
  ).body;
  assert.equal(mergeRequest.auto, false);
  assert.equal(mergeRequest.ready, true);
  assert.equal(mergeRequest.expected_head, fixture.head);
  const deliveryCount = requests.filter((request) =>
    /\/(commit|ship|merge)$/.test(request.path),
  ).length;

  await addTile("Connections");
  const connections = page.getByRole("region", {
    name: "Connections",
    exact: true,
  });
  await connections.getByText("ACP connection Doctor", {exact:true}).click();
  await connections.getByRole("button", {name:"Check ACP readiness", exact:true}).click();
  await connections.getByText("Configuration blocked", {exact:true}).waitFor();
  await connections.getByText("Profile is disabled.", {exact:true}).waitFor();
  await connections.getByRole("button", {name:"Edit Fixture ACP",exact:true}).click();
  await shot("goblins-home-acp-doctor.png");
  await connections.getByRole("button", { name: "MCP", exact: true }).click();
  await connections
    .getByRole("button", { name: "Browser tools", exact: false })
    .click();
  await connections
    .getByLabel("MCP tool", { exact: true })
    .selectOption("browser_snapshot");
  await connections.getByLabel("Approve this exact tool call").check();
  await connections.getByRole("button", { name: "Run approved tool" }).click();
  await connections.getByText("# Browser snapshot", { exact: false }).waitFor();
  assert.equal(
    requests.find((r) => r.path.includes("/mcp/")).body.project_id,
    "atlas",
  );
  await shot("goblins-home-connections.png");
  const toolPosts = requests.filter((request) =>
    request.path.includes("/mcp/"),
  ).length;
  operations.push({
    operation_id: "unknown-tool",
    project_id: "atlas",
    server_id: "browser-tools",
    tool: "browser_navigate",
    state: "uncertain",
    result: null,
    error: "Connection ended before a result arrived",
  });
  await page.reload();
  const recovered = page.getByRole("region", {
    name: "Connections",
    exact: true,
  });
  await recovered
    .getByText("1 tool operation has an unresolved outcome.", { exact: false })
    .waitFor();
  await recovered
    .locator("summary")
    .filter({ hasText: "Tool history" })
    .click();
  await recovered
    .getByRole("button", { name: "browser_navigate", exact: false })
    .click();
  await recovered
    .getByText("Connection ended before a result arrived", { exact: true })
    .waitFor();
  assert.equal(
    requests.filter((request) => request.path.includes("/mcp/")).length,
    toolPosts,
  );

  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByLabel("Focused workspace pane").waitFor();
  assert.equal(await page.locator(".mobile-pane>.pane").count(), 1);
  const paneOptions = await page
    .getByLabel("Focused workspace pane")
    .locator("option")
    .allTextContents();
  const conversationIndex = paneOptions.findIndex((label) =>
    label.startsWith("Chat · Review"),
  );
  await page
    .getByLabel("Focused workspace pane")
    .selectOption({ index: conversationIndex });
  await page
    .getByText("The controller and web workspace are connected.", {
      exact: true,
    })
    .waitFor();
  await page
    .getByLabel("Message", { exact: true })
    .fill("Mobile draft stays with this chat");
  await page.getByRole("button", { name: "Take over", exact: true }).click();
  await page.getByLabel("Terminal session", { exact: true }).waitFor();
  await expect(page.getByLabel("Terminal session", { exact: true })).toHaveValue("interactive-takeover");
  const takeoverRequest = requests
    .filter((request) => request.path.endsWith("/takeover"))
    .at(-1).body;
  assert.deepEqual(Object.keys(takeoverRequest), ["operation_id"]);
  assert.equal(typeof takeoverRequest.operation_id, "string");
  await page
    .getByLabel("Focused workspace pane")
    .selectOption({ index: conversationIndex });
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await page.getByRole("button", { name: "Take over", exact: true }).waitFor();
  assert.ok(
    requests.some(
      (request) =>
        request.path.includes("/takeovers/") &&
        request.path.endsWith("/cancel"),
    ),
  );
  chats[0].takeovers[0].state = "uncertain";
  await page
    .getByText("The terminal handoff needs inspection before queued messages can run.", {
      exact: true,
    })
    .waitFor();
  await page.getByRole("button", {name:"Queue message", exact:true}).click();
  const queue = page.getByRole("region",{name:"Queued messages"});
  await queue.getByText("Mobile draft stays with this chat", {exact:true}).waitFor();
  await queue.getByRole("button",{name:"Edit",exact:true}).click();
  await queue.getByRole("textbox",{name:"Edit queued message"}).fill("Updated follow-up");
  await queue.getByRole("button",{name:"Save edit"}).click();
  await queue.getByText("Updated follow-up",{exact:true}).waitFor();
  await queue.getByRole("button",{name:"Send next",exact:true}).click();
  await page.waitForFunction(() => document.querySelector(".message-queue") !== null);
  await queue.getByRole("button",{name:"Cancel message",exact:true}).click();
  await queue.waitFor({state:"hidden"});
  assert.equal(chats[0].turns.length,1);
  await page.getByLabel("Message",{exact:true}).fill("Mobile draft stays with this chat");
  chats[0].takeovers[0].state = "completed";
  await page.getByRole("button", { name: "Take over", exact: true }).waitFor();
  assert.equal(
    await page
      .getByRole("button", { name: "Send message", exact: true })
      .isEnabled(),
    true,
  );
  await shot("goblins-home-mobile.png");
  await addTile("Resources");
  await page.getByRole("region", { name: "Resources", exact: true }).waitFor();
  assert.equal(await page.locator(".mobile-pane>.pane").count(), 1);
  await page
    .getByLabel("Focused workspace pane")
    .selectOption({ index: conversationIndex });
  assert.equal(
    await page.getByLabel("Message", { exact: true }).inputValue(),
    "Mobile draft stays with this chat",
  );
  const kills = requests.filter((r) => r.path.endsWith("/kill")).length;
  await page
    .getByRole("button", { name: "Close focused view", exact: true })
    .click();
  assert.equal(requests.filter((r) => r.path.endsWith("/kill")).length, kills);
  await page.getByRole("button", { name: "Toggle project navigation", exact: true }).click();
  await page.getByRole("button", { name: "New chat", exact: true }).click();
  await page.getByRole("heading", { name: "What are we building?", exact: true }).waitFor();
  assert.equal(await page.getByLabel("Message", { exact: true }).inputValue(), "");
  assert.equal(requests.filter((r) => r.path.endsWith("/kill")).length, kills);
  await shot("goblins-home-mobile-start.png");
  assert.ok(
    await page.evaluate(
      () => document.documentElement.scrollWidth <= innerWidth,
    ),
  );
  assert.equal(
    requests.filter((request) => /\/(commit|ship|merge)$/.test(request.path))
      .length,
    deliveryCount,
  );
  await addTile("Command Center");
  const commandCenter = page.getByRole("region", {name: "Command Center", exact: true});
  await commandCenter.getByRole("radio", { name: "Run checks (recommended)" }).waitFor();
  await commandCenter.getByText("Run scoped tests", {exact:true}).waitFor();
  assert.equal(await commandCenter.locator('bdi[dir="ltr"]').filter({hasText: /^cargo test --locked scoped$/}).count(), 1);
  await commandCenter.getByText(JSON.stringify("/projects/atlas"), {exact:true}).waitFor();
  await commandCenter.getByText(JSON.stringify({command: "cargo test --locked scoped"}), {exact:true}).waitFor();
  await shot("goblins-home-permission.png");
  assert.equal(await commandCenter.getByRole("button", {name: /Allow always/}).count(), 0);
  await commandCenter.getByRole("button", {name: "Allow once · Run tests", exact:true}).click();
  await commandCenter.getByRole("heading", {name:"Agent permission request", exact:true}).waitFor({state:"hidden"});
  assert.deepEqual(fixture.permissionChoice, {option_index: 0});
  fixture.permissions = [{id: "22222222-2222-4222-8222-222222222222", chat_id: "fixture-acp", turn_id: "fixture-turn", title: "Run an unreadable command", tool_kind: "execute", command: null, is_whole: false, options: [{index: 0, kind: "allow_once", label: "Run it"}, {index: 1, kind: "reject_once", label: "Deny"}], created_at_ms: Date.now()}];
  await commandCenter.getByText("could not be shown whole", {exact: false}).waitFor();
  assert.equal(await commandCenter.getByRole("button", {name: /Allow once/}).count(), 0);
  await commandCenter.getByRole("button", {name: "Reject once · Deny", exact: true}).waitFor();
  fixture.permissions = [];
  await commandCenter.getByRole("group", { name: "Decision evidence chart", exact: true }).waitFor();
  assert.equal(await commandCenter.getByText("Ready for inspection. Shipping remains explicit.", {exact:true}).count(), 0);
  await commandCenter.getByText("Annotate component", {exact:false}).last().click();
  await commandCenter.getByRole("button", {name:"Annotate Decision evidence / Checks", exact:true}).click();
  await commandCenter.getByRole("textbox",{name:"Component annotation"}).fill("Show the cold-cache benchmark too.");
  await commandCenter.getByRole("button",{name:"Add annotation",exact:true}).click();
  await commandCenter.getByRole("region",{name:"Draft annotations"}).getByText("Show the cold-cache benchmark too.").waitFor();
  await commandCenter.getByRole("button", {name: "Send decision"}).click();
  await commandCenter.getByText("Decision history (1)").click();
  await commandCenter.getByText("Run checks", {exact: true}).waitFor();
  assert.deepEqual(question.answer, {kind: "annotated", decision: {kind:"choice",index:0}, annotations:[{target:"part:1:item:0",label:"Decision evidence / Checks",note:"Show the cold-cache benchmark too."}]});
  await commandCenter.getByRole("region",{name:"Recorded annotations"}).getByText("Show the cold-cache benchmark too.").waitFor();
  const beforeCrew = requests.length;
  await addTile("Crew");
  const crew = page.getByRole("region",{name:"Live crew",exact:true});
  await crew.getByRole("heading",{name:"Your crew",exact:true}).waitFor();
  await crew.getByLabel("Search crew",{exact:true}).fill("unlikely-no-match-123");
  await crew.getByText("No matching conversations.",{exact:true}).waitFor();
  await crew.getByLabel("Search crew",{exact:true}).fill("");
  const rosterEntry = crew.locator(".crew-session-row").first();
  await rosterEntry.waitFor();
  assert.ok(await rosterEntry.getAttribute("data-role"));
  assert.ok(await rosterEntry.getAttribute("data-activity"));
  assert.ok(await rosterEntry.locator(".crew-role-ribbon").innerText());
  const portrait=rosterEntry.locator(".crew-portrait-frame .pixel-goblin");
  await portrait.waitFor();
  assert.equal(await portrait.getAttribute("data-art-pack"),"classic");
  await rosterEntry.locator(".crew-session-title strong").waitFor();
  await rosterEntry.locator(".workshop-metadata").waitFor();
  await rosterEntry.locator(".workshop-provider-mark").waitFor();
  assert.ok(await rosterEntry.getAttribute("aria-describedby"));
  await page.emulateMedia({reducedMotion:"reduce"});
  await expect(rosterEntry).toHaveCSS("transition-duration","0s");
  await page.emulateMedia({reducedMotion:"no-preference"});
  await shot("goblins-home-crew.png");
  assert.equal(requests.length,beforeCrew);
  await page.getByRole("button",{name:"Add tile",exact:true}).click();
  const launcher = page.getByRole("region",{name:"Choose a workspace tile",exact:true});
  await launcher.getByLabel("Search workspace tools").fill("terminal");
  await launcher.getByRole("button",{name:"Terminal",exact:true}).waitFor();
  assert.equal(await launcher.getByRole("button",{name:"Files",exact:true}).count(),0);
  await launcher.getByLabel("Search workspace tools").fill("");
  await shot("goblins-home-launcher.png");
  // Exercise the actual tile picker and shared Terminal navigation at phone width.
  const beforeQuick = requests.length;
  await launcher.getByRole("button",{name:"Quick Connect",exact:true}).click();
  const quick=page.getByRole("region",{name:"Quick Connect",exact:true});
  await quick.getByText("No SSH hosts saved for this project.",{exact:true}).waitFor();
  assert.equal(requests.length,beforeQuick,"opening Quick Connect is read-only");
  await quick.getByLabel("Host name",{exact:true}).fill("Workshop Linux");
  await quick.getByLabel("Hostname or IP",{exact:true}).fill("workshop.example");
  await quick.getByLabel("SSH username",{exact:true}).fill("developer");
  await quick.getByRole("button",{name:"Save SSH host",exact:true}).click();
  const host=quick.locator("article.quick-host").filter({hasText:"Workshop Linux"});
  await host.getByRole("button",{name:"Open Terminal",exact:true}).waitFor();
  await shot("goblins-home-quick-connect.png");
  await host.getByRole("button",{name:"Open Terminal",exact:true}).click();
  const terminal=page.getByRole("region",{name:"Terminal",exact:true});
  await terminal.waitFor();
  const attempt=requests.filter(r=>r.path.includes("/quick-connect/ssh/")&&r.path.endsWith("/open")).at(-1);
  assert.ok(attempt);
  await expect(terminal.getByLabel("Terminal session",{exact:true})).toHaveValue(attempt.body.operation_id);
  await addTile("Quick Connect");
  await quick.getByText("Workshop Linux",{exact:true}).waitFor();
  await quick.getByRole("button",{name:"Inspect terminal",exact:true}).waitFor();
  await quick.getByRole("button",{name:"Code Goblins Host",exact:false}).click();
  await quick.getByText(/Neither is available in this candidate/).waitFor();
  await expect(quick.getByRole("button",{name:"Pair worker (not available)",exact:true})).toBeDisabled();
  // V1 Home crew is a read-only projection. Inspecting a real bound session
  // creates a view, never a second chat, turn, permission or kill operation.
  const beforeHomeCrew=requests.length;
  const fixtureProject=projects.find(p=>p.id==="atlas");
  const ceoChat={id:"home-ceo-fixture",title:"CEO Home fixture",kind:"claude_code",cwd:fixtureProject.cwd,model:null,created_at_ms:1,updated_at_ms:2,turns:[],takeovers:[]};
  const workerChat={...ceoChat,id:"home-worker-fixture",title:"Review scheduler",kind:"codex",updated_at_ms:3,turns:[{id:"home-worker-turn",session_id:"home-worker-session",state:"running",text:"Review scheduler",created_at_ms:1,updated_at_ms:2}]};
  chats.push(ceoChat,workerChat);
  fixture.ceoFixture={project_id:"atlas",chat_id:ceoChat.id};
  await page.evaluate(()=>{
    localStorage.removeItem("goblins.workspace.layout.v2.atlas");
    localStorage.setItem("goblins.workspace.project.v2","atlas");
    localStorage.setItem("goblins.preferences.navigation.v1","closed");
    localStorage.setItem("goblins.preferences.ceo-on-start.v1","on");
  });
  // Reload before widening: widening first would mount the old layout's terminals.
  await page.reload();
  await page.setViewportSize({width:1440,height:900});
  await page.locator(".desktop-workspace").waitFor();
  const ceoHome=page.getByRole("region",{name:"Chat: CEO Home fixture",exact:true});
  await ceoHome.getByRole("heading",{name:"What should the Goblins work on today?",exact:true}).waitFor();
  const homeCrew=ceoHome.getByRole("region",{name:"Goblins at work",exact:true});
  const inspectWorker=homeCrew.getByRole("button",{name:"Inspect Review scheduler · Atlas · Working",exact:true});
  await inspectWorker.waitFor();
  await expect(inspectWorker.locator(".pixel-goblin")).toHaveAttribute("data-art-pack","classic");
  await shot("goblins-home-ceo-crew.png");
  await inspectWorker.click();
  const workerPane=page.getByRole("region",{name:"Chat: Review scheduler",exact:true});
  await workerPane.waitFor();
  assert.ok(await ceoHome.isVisible());
  assert.ok(await page.locator(".flexlayout__splitter").count());
  const tabsBeforeRepeat=await page.locator(".flexlayout__tab_button").count();
  await inspectWorker.click();
  assert.equal(await page.locator(".flexlayout__tab_button").count(),tabsBeforeRepeat);
  assert.equal(requests.length,beforeHomeCrew);
  await shot("goblins-home-ceo-inspect.png");
  fixture.ceoFixture=null;
  await page.setViewportSize({width:390,height:844});
  // First-run help remains accessible before any project exists, at phone width.
  projects.length = 0;
  await page.reload();
  await page.getByRole("heading", { name: "Open a project", exact: true }).waitFor();
  await page.locator(".first-project").getByRole("button", { name: "Help & setup", exact: true }).click();
  await help.waitFor();
  await help.getByText("Select an existing project on the machine running Goblins.", { exact: true }).waitFor();
  await help.getByRole("button", { name: "Add", exact: true }).click();
  await page.getByRole("dialog", { name: "Add project", exact: true }).waitFor();
  await page.getByRole("button", { name: "Close project form", exact: true }).click();
  assert.deepEqual(errors, []);
  console.log(
    "Home browser check passed: native chat and explicit takeover, authenticated live PTY + credits, tile drag, resize and maximize/restore, independent layouts, bounded task resume, context, fresh verification/commit/ship/merge, durable MCP approval history, mobile focus, and view-close isolation.",
  );
} catch (error) {
  await shot("goblins-home-failure.png");
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
