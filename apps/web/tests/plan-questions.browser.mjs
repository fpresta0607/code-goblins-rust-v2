import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, LONG_PLAN_QUESTIONS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const DESKTOP = { width: 1440, height: 900 };
const WIDTHS = [
  ["phone", { width: 390, height: 844 }],
  ["laptop", { width: 1024, height: 768 }],
  ["desktop", DESKTOP],
  ["wide", { width: 1920, height: 1080 }],
];
const POLLED = { timeout: 15_000 };
const [SCHEMA, ATTEMPTS, REGION] = LONG_PLAN_QUESTIONS;

const fixture = fixtureFor("reviewing-long-plan");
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
const ceo = page.getByRole("region", { name: "CEO", exact: true });
const commandCenter = page.locator('[data-feature="command-center"]');
const card = page.locator('[data-feature="plan-card"]');
const article = card.locator("article");
const notesPanel = card.getByRole("complementary", { name: "Your notes", exact: true });
const notes = notesPanel.getByRole("listitem");
const noteBody = (index) => notes.nth(index).getByRole("button").first();
const keycap = notesPanel.locator("[data-keycap]");
const question = (asked) => card.getByRole("radiogroup", { name: asked.question, exact: true });
const option = (asked, label) => question(asked).getByRole("radio", { name: new RegExp(`^${label}`) });
const answeredOnly = notesPanel.getByText("Every question has an answer. Send them so the CEO can revise the plan with them", { exact: true });
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode().catch(() => {})));
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });

function hasLoaded() {
  return ![...document.querySelectorAll(".ui [role='status']")].some((line) => /^(?:Loading|Opening)/.test(line.textContent.trim()));
}

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui textarea, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

const checkDesign = async (label) => {
  await card.waitFor();
  await page.waitForFunction(hasLoaded);
  await page.mouse.move(0, 0);
  await settle();
  const found = await page.evaluate(inspectUi);
  for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${label}: ${rule}`);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${label}: no sideways scroll`);
  assert.deepEqual(await page.evaluate(outsideViewport), [], `${label}: every control is on screen`);
};

const picture = async (name) => {
  if (!output) return;
  await mkdir(output, { recursive: true });
  await page.screenshot({ path: path.join(output, `${name}.png`) });
};

const checkLayout = async (label) => {
  const [plan, aside] = await Promise.all([article.boundingBox(), notesPanel.boundingBox()]);
  const key = await keycap.boundingBox();
  assert.ok(key.x >= aside.x - 1 && key.x + key.width <= aside.x + aside.width + 1, `${label}: the primary action fits inside the notes column`);
  if (aside.x >= plan.x + plan.width - 2) {
    const body = await card.boundingBox();
    assert.ok(Math.abs(plan.y + plan.height - (body.y + body.height)) <= 2 && Math.abs(aside.y + aside.height - (body.y + body.height)) <= 2, `${label}: both columns reach the foot of the card`);
    await expect(notesPanel.getByText(/^Your notes/).first(), `${label}: the notes stay in view beside the plan`).toBeInViewport();
    return "columns";
  }
  const jump = article.getByRole("button", { name: /^Your notes \d/ });
  await expect(jump, `${label}: one press reaches the notes`).toBeVisible();
  return "stacked";
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click(POLLED);
  await card.getByRole("heading", { name: "Checkout retries", exact: true }).waitFor();
  await page.waitForFunction(hasLoaded);
  await expect(card.getByRole("radiogroup")).toHaveCount(3);
  await expect(option(SCHEMA, "Move to v2")).toContainText("recommended");
  for (const [asked, stageTitle] of [
    [SCHEMA, "Add the retry table"],
    [ATTEMPTS, "Retry failed charges"],
    [REGION, "Roll out the retries"],
  ]) {
    const stageSection = card.getByRole("region", { name: stageTitle, exact: true });
    await expect(stageSection.getByRole("radiogroup", { name: asked.question, exact: true }), "a question sits in the stage it belongs to").toHaveCount(1);
  }

  await option(SCHEMA, "Move to v2").click();
  await expect(option(SCHEMA, "Move to v2")).toHaveAttribute("aria-checked", "true");
  await expect(notes).toHaveCount(1);
  await expect(notes.first()).toContainText(SCHEMA.question);
  await expect(notes.first()).toContainText("Move to v2");
  await expect(keycap, "one answer is enough for Send to take Approve's place").toHaveText("Send");
  await expect(notesPanel.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await expect(article.getByRole("button", { name: "Note 1", exact: true }), "an answered question wears its note's number").toBeVisible();
  await option(SCHEMA, "Keep v1").click();
  await expect(notes, "a second press changes the answer in place").toHaveCount(1);
  await expect(notes.first()).toContainText("Keep v1");
  await expect(option(SCHEMA, "Move to v2")).toHaveAttribute("aria-checked", "false");
  await expect(notesPanel.getByRole("button", { name: "Edit note 1", exact: true }), "an answer changes by pressing another option").toHaveCount(0);

  await option(ATTEMPTS, "Three").click();
  await option(REGION, "Europe").click();
  await expect(answeredOnly, "with every question answered the card says what to press and why").toBeVisible();
  await expect(keycap).toHaveText("Send");

  await notesPanel.getByRole("button", { name: "Remove note 3", exact: true }).click();
  await notesPanel.getByRole("button", { name: "Remove note 3", exact: true }).click();
  await expect(notes).toHaveCount(2);
  await expect(option(REGION, "Europe"), "removing an answer clears it from the question").toHaveAttribute("aria-checked", "false");
  await expect(answeredOnly).toHaveCount(0);
  await option(REGION, "Europe").click();

  await card.getByRole("button", { name: /^Roll out the retries/ }).click();
  const field = notesPanel.getByRole("textbox", { name: "Add a note", exact: true });
  await expect(field).toBeFocused();
  await field.fill("Watch support tickets daily.");
  await notesPanel.getByRole("button", { name: "Add note", exact: true }).click();
  await expect(notes).toHaveCount(4);
  await expect(answeredOnly, "a note beside the answers is sent with them").toHaveCount(0);
  await expect(keycap).toHaveText("Send");
  await expect(article.getByRole("button", { name: /^Note \d+$/ }), "every answer and note is numbered in the plan").toHaveCount(4);

  await article.evaluate((element) => element.scrollTo({ top: element.scrollHeight }));
  await expect(question(SCHEMA)).not.toBeInViewport();
  await noteBody(0).focus();
  await expect(question(SCHEMA), "focusing a note brings what it points at into view").toBeInViewport();
  await expect(question(SCHEMA).locator("..").locator(".bg-waiting\\/30")).toHaveCount(1);

  await commandCenter.getByRole("button", { name: "Maximize", exact: true }).click();
  await expect(ceo, "full screen covers the CEO's column").toBeHidden();
  const crewBox = await crew.boundingBox();
  const fullBox = await commandCenter.boundingBox();
  assert.ok(Math.abs(fullBox.x - (crewBox.x + crewBox.width)) <= 2 && Math.abs(fullBox.x + fullBox.width - DESKTOP.width) <= 2, "the tile takes the whole window beside the sidebar");
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    await checkDesign(`full screen ${theme}`);
    assert.equal(await checkLayout(`full screen ${theme}`), "columns");
    await picture(`plan-long-full-${theme}`);
  }
  await setTheme("night");
  await noteBody(1).focus();
  await page.keyboard.press("Escape");
  await expect(ceo, "Escape leaves full screen").toBeVisible();
  await expect(commandCenter.getByRole("button", { name: "Maximize", exact: true })).toBeVisible();

  const layouts = {};
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of WIDTHS) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await checkDesign(`${label} ${theme}`);
      layouts[label] = await checkLayout(`${label} ${theme}`);
      await picture(`plan-long-${label}-${theme}`);
    }
  }
  await setTheme("night");
  assert.deepEqual(layouts, { phone: "stacked", laptop: "stacked", desktop: "columns", wide: "columns" });

  await page.setViewportSize(WIDTHS[1][1]);
  await page.waitForFunction(hasLoaded);
  const jump = article.getByRole("button", { name: /^Your notes \d/ });
  await jump.click();
  await expect(notesPanel).toBeFocused();
  await expect(notesPanel.getByText(/^Your notes/).first()).toBeInViewport();
  await page.setViewportSize(DESKTOP);
  await page.waitForFunction(hasLoaded);

  await keycap.click();
  await notesPanel.getByRole("status").filter({ hasText: "Notes sent to the CEO" }).waitFor();
  const [sent] = requests.filter((request) => request.path === "/v2/portfolio/proposals/launch/revise");
  assert.deepEqual(sent.body.notes, [
    { anchor: { kind: "question", question_id: "schema-version", option_id: "v1" }, text: "Keep v1" },
    { anchor: { kind: "question", question_id: "attempts", option_id: "three" }, text: "Three" },
    { anchor: { kind: "question", question_id: "region", option_id: "eu" }, text: "Europe" },
    { anchor: { kind: "part", component_id: "stages", part_id: "rollout" }, text: "Watch support tickets daily." },
  ]);
  await expect(card.getByRole("radio").first(), "answers are a record once sent").toBeDisabled();

  assert.deepEqual(errors, []);
  console.log(
    "Plan questions browser check passed against the fixture controller: a long plan of five stages with pictures and three questions in place, one press answers and a second changes the answer, answers removed and sent with a note in one submission, the primary action explained when every question is answered, a focused note bringing its target into view, the tile full screen over the CEO and back with Escape, columns or a one-press jump to the notes at four widths, both themes.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "plan-questions-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
