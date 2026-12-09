import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const POLLED = { timeout: 15_000 };
const CHANGED = "This plan changed and was read again";

const fixture = fixtureFor("editing-plan");
const { requests } = fixture;
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: DESKTOP, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() !== "error" || isUnservedRoute(url) || fixture.failedOnPurpose.has(url)) return;
  errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const card = page.locator('[data-feature="plan-card"]');
const editor = card.locator('[data-feature="plan-edit"]');
const naming = card.locator('[data-feature="plan-save"]');
const notesPanel = card.getByRole("complementary", { name: "Your notes", exact: true });
const edit = card.getByRole("button", { name: "Edit", exact: true });
const savePlaybook = card.getByRole("button", { name: "Save playbook", exact: true });
const approve = card.getByRole("button", { name: "Approve", exact: true });
const save = editor.getByRole("button", { name: "Save", exact: true });
const cancel = editor.getByRole("button", { name: "Cancel", exact: true });
const stages = editor.getByRole("list", { name: "Stages", exact: true }).getByRole("listitem");
const titleOf = (number) => editor.getByRole("textbox", { name: `Stage ${number} title`, exact: true });
const instructionOf = (number) => editor.getByRole("textbox", { name: `Stage ${number} instruction`, exact: true });
const rule = (number) => editor.getByRole("textbox", { name: `Rule ${number}`, exact: true });
const inStage = (number, name) => stages.nth(number - 1).getByRole("button", { name, exact: true });
const waitsFor = (number, title) => stages.nth(number - 1).getByRole("group", { name: `Stage ${number} waits for`, exact: true }).getByRole("checkbox", { name: title, exact: true });
const shownStage = (title) => card.locator("article").getByRole("heading", { name: title, exact: true });
const name = naming.getByRole("textbox", { name: "Playbook name", exact: true });
const sent = (suffix) => requests.filter((request) => request.path.endsWith(suffix));
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function hasLoaded() {
  return ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^(?:Loading|Opening)\b/.test(line.textContent.trim()));
}

const review = async (label) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [width, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await card.waitFor();
      await page.waitForFunction(hasLoaded);
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [ruleName, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label} ${theme} ${width}: ${ruleName}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label} ${theme} ${width}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${label} ${theme} ${width}: every control is on screen`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${label}-${theme}-${width}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
};

const propose = (id, title, isEditable = true) => {
  const spec = structuredClone(fixture.proposalSpecs.get("retry"));
  fixture.proposalSpecs.set(id, { ...spec, id: `plan-${id}`, title });
  if (isEditable) fixture.proposalGraphs.set(id, structuredClone(fixture.proposalGraphs.get("retry")));
  fixture.proposals.push({ id, chat_id: "ceo-chat", created_at_ms: Date.now(), plan_id: `plan-${id}`, title, node_count: 2, project_ids: ["atlas", "studio"], state: "pending", ...(isEditable ? { revision: 1 } : {}) });
};

const reviseAsTheCeo = (id, title) => {
  const graph = fixture.proposalGraphs.get(id);
  graph.stages[0].title = title;
  fixture.proposalSpecs.get(id).nodes[0].task.title = title;
  fixture.proposals.find((proposal) => proposal.id === id).revision += 1;
};

const openCard = async (title) => {
  const close = page.locator('[data-feature="command-center"]').getByRole("button", { name: "Close tile", exact: true });
  if (await close.count()) await close.click();
  await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click(POLLED);
  await card.getByRole("heading", { name: title, exact: true }).waitFor();
  await page.waitForFunction(hasLoaded);
};

const settleProposal = async (id) => {
  fixture.proposals.find((proposal) => proposal.id === id).state = "declined";
  await crew.getByRole("button", { name: "Command Center", exact: true }).waitFor(POLLED);
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await openCard("Checkout retry");
  await expect(edit).toBeVisible();
  await expect(savePlaybook).toBeVisible();
  await expect(card.locator("[data-keycap]"), "the card keeps one primary action").toHaveText("Approve");
  await review("plan-editing-card");

  await edit.click();
  await editor.waitFor();
  await expect(notesPanel, "the editor is its own view").toHaveCount(0);
  await expect(card.locator("[data-keycap]"), "the editor's one primary action is Save").toHaveText("Save");
  await expect(save, "nothing is sent until something changed").toBeDisabled();
  await expect(rule(1)).toHaveValue("Keep the change small.");
  await expect(stages).toHaveCount(2);
  await expect(titleOf(1)).toHaveValue("Retry failed charges");
  await expect(titleOf(2)).toHaveValue("Show the retry banner");
  await expect(inStage(1, "Role: Implement")).toHaveAttribute("aria-pressed", "true");
  await expect(inStage(2, "Role: Review")).toHaveAttribute("aria-pressed", "true");
  await expect(waitsFor(2, "Retry failed charges")).toBeChecked();
  await expect(waitsFor(1, "Show the retry banner"), "a stage is not offered a wait that would close a ring").toHaveCount(0);
  await expect(inStage(1, "Move up")).toBeDisabled();
  await expect(inStage(2, "Move down")).toBeDisabled();
  await review("plan-editing-open");

  await titleOf(2).fill("Tell the customer");
  await inStage(2, "Role: Verify").click();
  await expect(inStage(2, "Role: Verify")).toHaveAttribute("aria-pressed", "true");
  await expect(inStage(2, "Role: Review")).toHaveAttribute("aria-pressed", "false");
  await editor.getByRole("button", { name: "Add rule", exact: true }).click();
  await rule(2).fill("Say what was checked.");
  await editor.getByRole("button", { name: "Add stage", exact: true }).click();
  await expect(stages).toHaveCount(3);
  await expect(titleOf(3)).toBeFocused();
  await expect(waitsFor(3, "Tell the customer"), "a new stage waits for the last one").toBeChecked();
  await expect(inStage(3, "Project: Studio"), "a new stage starts in the project of the stage before it").toHaveAttribute("aria-pressed", "true");
  await inStage(3, "Project: Atlas").click();
  await waitsFor(3, "Tell the customer").click();
  await waitsFor(3, "Retry failed charges").click();
  await inStage(3, "Role: Plan").click();
  await expect(save).toBeEnabled();
  await save.click();
  await expect(editor.getByRole("alert"), "the engine's one reason is shown").toHaveText("invalid state: stage 3 needs a title and an instruction");
  await expect(stages, "a refused edit stays on screen").toHaveCount(3);
  await titleOf(3).fill("Check the receipt");
  await instructionOf(3).fill("Read the receipt the bank sends back.");
  await inStage(3, "Move up").click();
  await expect(titleOf(2)).toHaveValue("Check the receipt");
  await expect(titleOf(3)).toHaveValue("Tell the customer");
  await waitsFor(3, "Check the receipt").click();
  await review("plan-editing-changed");
  await save.click();
  await editor.waitFor({ state: "detached" });
  const [refused, stored] = sent("/proposals/retry/graph");
  assert.equal(refused.body.revision, 1);
  assert.deepEqual(stored.body, {
    revision: 1,
    graph: {
      rules: ["Keep the change small.", "Say what was checked."],
      stages: [
        { id: "charge", title: "Retry failed charges", role: "implement", depends_on: [], project_id: "atlas", instruction: "Retry a failed charge twice, then hand the order to support." },
        { id: "stage-1", title: "Check the receipt", role: "plan", depends_on: ["charge"], project_id: "atlas", instruction: "Read the receipt the bank sends back." },
        { id: "banner", title: "Tell the customer", role: "verify", depends_on: ["charge", "stage-1"], project_id: "studio", instruction: "Tell the customer the charge is being retried." },
      ],
    },
  });
  for (const title of ["Retry failed charges", "Check the receipt", "Tell the customer"]) await expect(shownStage(title)).toBeVisible();
  await expect(card.getByRole("alert")).toHaveCount(0);
  await expect(notesPanel.getByText("This plan changed after you opened it"), "the owner's own edit is not a change behind his back").toHaveCount(0);
  await review("plan-editing-saved");

  await edit.click();
  await inStage(2, "Remove Check the receipt").click();
  await inStage(2, "Remove Check the receipt").click();
  await expect(stages).toHaveCount(2);
  await expect(waitsFor(2, "Retry failed charges"), "the stage that waited for the removed one still waits for the other").toBeChecked();
  await expect(waitsFor(2, "Check the receipt")).toHaveCount(0);
  await cancel.click();
  await editor.waitFor({ state: "detached" });
  await expect(shownStage("Check the receipt"), "a cancelled edit changes nothing").toBeVisible();
  assert.equal(sent("/proposals/retry/graph").length, 2);

  await approve.click();
  await notesPanel.getByRole("status").filter({ hasText: "Approved" }).waitFor();
  assert.deepEqual(
    sent("/proposals/retry/approve").map((request) => request.body),
    [{ revision: 2 }],
    "the approval names the revision on screen",
  );
  await crew.getByRole("button", { name: "Command Center", exact: true }).waitFor(POLLED);

  propose("receipt", "Receipt banner");
  await openCard("Receipt banner");
  await edit.click();
  await titleOf(1).fill("Retry once");
  reviseAsTheCeo("receipt", "Retry failed charges twice");
  await save.click();
  await editor.waitFor({ state: "detached" });
  await card.getByRole("status").filter({ hasText: CHANGED }).waitFor();
  await expect(shownStage("Retry failed charges twice"), "the card shows the plan as it is now").toBeVisible();
  await expect(shownStage("Retry once")).toHaveCount(0);
  assert.equal(fixture.proposalGraphs.get("receipt").stages[0].title, "Retry failed charges twice", "a stale edit stores nothing");
  await expect(card.getByRole("alert"), "a refused edit is the plain line, not a failure").toHaveCount(0);
  await review("plan-editing-read-again");
  reviseAsTheCeo("receipt", "Retry failed charges three times");
  await approve.click();
  await shownStage("Retry failed charges three times").waitFor();
  assert.equal(fixture.plans.some((plan) => plan.id === "plan-receipt"), false, "a plan that changed is not approved unseen");
  await approve.click();
  await notesPanel.getByRole("status").filter({ hasText: "Approved" }).waitFor();
  assert.deepEqual(
    sent("/proposals/receipt/approve").map((request) => request.body),
    [{ revision: 2 }, { revision: 3 }],
  );
  await crew.getByRole("button", { name: "Command Center", exact: true }).waitFor(POLLED);

  propose("export", "Export retries");
  await openCard("Export retries");
  await savePlaybook.click();
  await expect(name).toBeFocused();
  await review("plan-editing-naming");
  await name.fill("Bug fix");
  await name.press("Enter");
  await expect(card.getByRole("alert")).toHaveText("invalid state: a built-in playbook cannot be renamed, removed or overwritten");
  await name.fill("Retry fixes");
  await naming.getByRole("button", { name: "Save", exact: true }).click();
  await card.getByRole("status").filter({ hasText: "Saved as Retry fixes" }).waitFor();
  await expect(naming).toHaveCount(0);
  await expect(card.getByRole("alert")).toHaveCount(0);
  assert.deepEqual(
    sent("/v2/playbooks").map((request) => request.body),
    [
      { name: "Bug fix", proposal_id: "export", revision: 1 },
      { name: "Retry fixes", proposal_id: "export", revision: 1 },
    ],
  );
  assert.deepEqual(
    fixture.playbooks.map((playbook) => [playbook.title, playbook.is_builtin]),
    [
      ["Bug fix", true],
      ["Retry fixes", false],
    ],
  );
  await savePlaybook.click();
  await name.press("Escape");
  await expect(naming).toHaveCount(0);
  await expect(savePlaybook).toBeFocused();
  await settleProposal("export");

  propose("footer", "Footer retries", false);
  await openCard("Footer retries");
  await expect(approve).toBeVisible();
  await expect(edit, "a plan whose graph the engine does not serve offers no edit").toHaveCount(0);
  await expect(savePlaybook).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    "Plan editing browser check passed against the fixture controller: Edit and Save playbook on the plan card, a stage renamed, its role and what it waits for changed, a rule and a stage added, a stage moved and one removed, a refused edit kept on screen with the engine's reason, the saved graph sent with the revision shown and approved at the new revision, a cancelled edit sending nothing, a stale edit and a stale approval refused and the card read again, a playbook saved under a name with a built-in name refused, no edit where the engine serves no graph, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "plan-editing-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
