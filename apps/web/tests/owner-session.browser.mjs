import assert from "node:assert/strict";
import { chromium } from "@playwright/test";
import { createFixtureController, isUnservedRoute, OWNER_TOKEN, origin } from "./fixture-controller.mjs";

const DESKTOP = { width: 1440, height: 900 };
const STORAGE_KEY = "goblins-owner-token";

const fixture = createFixtureController();
fixture.permissions = [];
fixture.question.answer = { kind: "skip" };

const errors = [];
const browser = await chromium.launch({ headless: true, executablePath: process.env.GOBLINS_TEST_CHROMIUM });

async function openTab() {
  const context = await browser.newContext({ viewport: DESKTOP, serviceWorkers: "block" });
  const page = await context.newPage();
  const goWithoutCode = page.goto.bind(page);
  const asked = [];
  const documents = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    const { url } = message.location();
    if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
  });
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.pathname.startsWith("/v2/")) asked.push(url.pathname);
  });
  page.on("response", async (response) => {
    if (response.request().resourceType() === "document" && response.status() === 200) documents.push(await response.text());
  });
  await fixture.install(page);
  return { page, goWithoutCode, asked, documents };
}

const crew = (page) => page.getByRole("complementary", { name: "Crew", exact: true });
const closed = (page) => page.getByRole("heading", { name: "Open Goblins again", exact: true });
const stored = (page) => page.evaluate((key) => sessionStorage.getItem(key), STORAGE_KEY);
const launches = (tab) => tab.asked.filter((path) => path === "/v2/launch").length;

try {
  const owner = await openTab();
  await owner.page.goto(origin);
  await crew(owner.page).waitFor();
  assert.equal(owner.page.url(), `${origin}/`, "the launch code leaves the address");
  assert.equal(await stored(owner.page), OWNER_TOKEN);
  assert.equal(launches(owner), 1);
  assert.ok(!(await owner.page.content()).includes(OWNER_TOKEN), "the token is never in the page");
  assert.ok(owner.documents.every((html) => !html.includes(OWNER_TOKEN)), "the served page carries no token");
  assert.ok(!(await owner.page.evaluate(() => Object.values(localStorage).join("\n"))).includes(OWNER_TOKEN));

  await owner.page.reload();
  await crew(owner.page).waitFor();
  assert.equal(launches(owner), 1, "a reload uses the tab's session");
  assert.ok(owner.documents.every((html) => !html.includes(OWNER_TOKEN)));

  const stranger = await openTab();
  await stranger.goWithoutCode(origin);
  await closed(stranger.page).waitFor();
  await stranger.page.getByText("goblinsd open", { exact: true }).waitFor();
  assert.deepEqual(stranger.asked, [], "a tab without a code asks the engine for nothing");
  assert.equal(await stored(stranger.page), null);

  const address = fixture.launchAddress(origin);
  const first = await openTab();
  await first.goWithoutCode(address);
  await crew(first.page).waitFor();
  const replay = await openTab();
  await replay.goWithoutCode(address);
  await closed(replay.page).waitFor();
  assert.equal(replay.page.url(), `${origin}/`);
  assert.equal(await stored(replay.page), null, "a used code is refused");
  assert.deepEqual(replay.asked, ["/v2/launch"]);

  const shell = await openTab();
  await shell.page.route(`${origin}/launch-again`, (route) => route.fulfill({ status: 204, body: "" }));
  const refused = new URL(origin);
  refused.hash = `launch=${"0".repeat(64)}&shell`;
  await shell.goWithoutCode(refused.href);
  await closed(shell.page).waitFor();
  const again = shell.page.waitForRequest(`${origin}/launch-again`);
  await shell.page.getByRole("button", { name: "Try again", exact: true }).click();
  await again;

  const expired = await openTab();
  for (const path of ["/v2/ui-state", "/v2/projects"]) {
    fixture.failedOnPurpose.add(origin + path);
    await expired.page.route(origin + path, (route) => route.fulfill({ status: 403, json: {} }));
  }
  await expired.page.route(origin + "/launch-again", (route) => route.fulfill({ status: 204, body: "" }));
  await expired.goWithoutCode(fixture.launchAddress(origin + "/#shell"));
  await expired.page.getByText("The engine restarted. Choose Reconnect.", { exact: true }).first().waitFor({ timeout: 10000 });
  const reconnect = expired.page.waitForRequest(origin + "/launch-again", { timeout: 5000 });
  await expired.page.locator('[data-note="unsaved"]').getByRole("button", { name: "Try again" }).click();
  await reconnect;

  assert.deepEqual(errors, []);
  console.log(
    "Owner session browser check passed against the fixture controller: a fresh launch code leaves the address and opens Home with the token in the tab's session storage only, a reload keeps working without a code, a tab without a code shows the closed screen and asks the engine for nothing, a used code is refused, the served page never carries the token, and in the shell Try again asks the shell for a new code.",
  );
} finally {
  await browser.close();
}
