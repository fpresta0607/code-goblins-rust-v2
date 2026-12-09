import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { isUnservedRoute, origin } from "./fixture-controller.mjs";

const output = process.env.GOBLINS_SCREENSHOT_DIR;
const SEARCH_APPROVAL = { operation_id: "approval-search", project_id: "atlas", server_id: "github", tool: "search_issues", state: "awaiting_approval", arguments: { query: "login" }, created_at_ms: Date.now() };

const fixture = fixtureFor("ready");
const { question, approvals } = fixture;
const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });
const page = await browser.newPage({ viewport: VIEWPORTS.desktop, serviceWorkers: "block" });
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const heroField = page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true });
const expectTitle = (title, label) => expect(page, label).toHaveTitle(title);

try {
  await page.goto(origin);
  await heroField.waitFor();
  await expectTitle("Goblins", "nothing waits, so the title is plain");

  question.answer = null;
  await expect(crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true })).toBeVisible();
  await expectTitle("(1) Goblins", "a waiting card puts its count on the title");
  approvals.push({ ...SEARCH_APPROVAL });
  await expectTitle("(2) Goblins", "the title counts every waiting card");

  fixture.away.turnOn();
  await expect(crew.getByRole("button", { name: "Command Center", exact: true })).toBeVisible();
  await expectTitle("Goblins", "no count while Away is on");
  fixture.away.switch = { state: "unreadable", reason: "its stored record is not a known switch state" };
  await page.getByRole("alert").filter({ hasText: "Away cannot be read" }).waitFor();
  await expectTitle("Goblins", "no count while Away cannot be read");
  fixture.away.switch = { state: "off" };
  fixture.away.openStretch = null;
  await expectTitle("(2) Goblins", "the count returns when Away is off");

  question.answer = { kind: "skip" };
  approvals.splice(0);
  await expectTitle("Goblins", "the title is plain again at zero");

  assert.deepEqual(errors, []);
  console.log("Attention browser check passed against the fixture controller: the title carries the waiting count, none while Away is on or unreadable, and is plain at zero.");
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "attention-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
