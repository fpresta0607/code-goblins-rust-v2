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
const OPERATION_ID = /^operation-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const POLLED = { timeout: 15_000 };
const PICTURE_ROUTE = /\/v2\/projects\/[^/]+\/image\?/;

const fixture = fixtureFor("reviewing-plan");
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
const notesPanel = card.getByRole("complementary", { name: "Your notes", exact: true });
const field = notesPanel.getByRole("textbox", { name: "Add a note", exact: true });
const target = notesPanel.locator("[aria-live='polite']");
const notes = notesPanel.getByRole("listitem");
const noteBody = (index) => notes.nth(index).getByRole("button").first();
const stage = (title) => card.getByRole("button", { name: new RegExp(`^${title}`) });
const picture = card.getByRole("button", { name: "Point on App icon", exact: true });
const marker = picture.locator("span[aria-hidden='true']");
const send = notesPanel.getByRole("button", { name: /^Send \d/ });
const keycap = notesPanel.locator("[data-keycap]");
const revisions = () => requests.filter((request) => request.path.endsWith("/revise"));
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

function wordCenter(textField, word) {
  const text = textField.previousElementSibling.firstChild;
  const start = text.textContent.indexOf(word);
  const range = document.createRange();
  range.setStart(text, start);
  range.setEnd(text, start + word.length);
  const box = range.getBoundingClientRect();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

const review = async (name, prepare = async () => {}) => {
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const [label, viewport] of [["desktop", DESKTOP], ["phone", PHONE]]) {
      await page.setViewportSize(viewport);
      await expect(crew).toHaveCount(label === "phone" ? 0 : 1);
      await card.waitFor();
      await page.waitForFunction(hasLoaded);
      await prepare();
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${label}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${label}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${name} ${theme} ${label}: every control is on screen`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${label}.png`) });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
};

const expectMarkerAt = async (x, y) => {
  await expect(marker).toHaveCount(1);
  const [frame, mark] = await Promise.all([picture.boundingBox(), marker.boundingBox()]);
  const at = { x: (mark.x + mark.width / 2 - frame.x) / frame.width, y: (mark.y + mark.height / 2 - frame.y) / frame.height };
  assert.ok(Math.abs(at.x - x) < 0.02 && Math.abs(at.y - y) < 0.02, `the marker sits at ${x}, ${y}, not ${at.x}, ${at.y}`);
};

const addNote = async (words, text, how = "Enter") => {
  await expect(field).toBeFocused();
  await expect(target).toHaveText(`On ${words}`);
  const before = await notes.count();
  await field.fill(text);
  if (how === "arrow") await notesPanel.getByRole("button", { name: "Add note", exact: true }).click();
  else await field.press("Enter");
  await expect(notes).toHaveCount(before + 1);
  await expect(notes.last()).toContainText(words);
  await expect(notes.last()).toContainText(text);
};

const propose = (id, title, revision) => {
  fixture.proposalSpecs.set(id, { ...fixture.proposalSpecs.get("retry"), id: `plan-${id}`, title });
  fixture.proposals.push({ id, chat_id: "ceo-chat", created_at_ms: Date.now(), plan_id: `plan-${id}`, title, node_count: 2, project_ids: ["atlas", "studio"], state: "pending", ...(revision === undefined ? {} : { revision }) });
};

const openCard = async (title) => {
  const close = page.locator('[data-feature="command-center"]').getByRole("button", { name: "Close tile", exact: true });
  if (await close.count()) await close.click();
  await crew.getByRole("button", { name: "Command Center, 1 waiting", exact: true }).click(POLLED);
  await card.getByRole("heading", { name: title, exact: true }).waitFor();
};

const settleProposal = async (id) => {
  fixture.proposals.find((proposal) => proposal.id === id).state = "declined";
  await crew.getByRole("button", { name: "Command Center", exact: true }).waitFor(POLLED);
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await openCard("Checkout retry");
  await card.getByText("The CEO proposes this plan", { exact: true }).waitFor();
  await picture.waitFor();
  await expect(notesPanel.getByText("Select words, a stage or a spot on a picture", { exact: true }), "with nothing selected the card says what to do first").toBeVisible();
  await expect(notesPanel.getByText("The CEO gets them all at once when you send", { exact: true })).toBeVisible();
  await expect(field, "no note field until something is marked").toHaveCount(0);
  await expect(notesPanel.getByRole("button", { name: "Add note", exact: true }), "no arrow until something is marked").toHaveCount(0);
  await expect(send, "nothing to send, so no send action").toHaveCount(0);
  await expect(keycap, "with no notes, Approve plan is the one keycap").toHaveText("Approve plan");
  await expect(keycap).toBeEnabled();
  await expect(keycap).toHaveAttribute("aria-description", "The CEO starts the plan as written");
  await expect(notesPanel.getByText("The CEO starts the plan as written", { exact: true })).toBeVisible();
  const declinePlan = notesPanel.getByRole("button", { name: "Decline plan", exact: true });
  await expect(declinePlan).toBeEnabled();
  await declinePlan.hover();
  await expect(notesPanel.getByText("The CEO drops the plan", { exact: true }), "each action says what it does to the plan").toBeVisible();
  await page.mouse.move(0, 0);
  for (const name of ["Retry failed charges instruction", "Show the retry banner instruction"]) await expect(card.getByRole("textbox", { name, exact: true })).toHaveAttribute("aria-readonly", "true");
  const chargeText = card.getByRole("textbox", { name: "Retry failed charges instruction", exact: true });
  const sent = await chargeText.inputValue();
  await chargeText.focus();
  await page.keyboard.type("x");
  await page.keyboard.press("Backspace");
  await expect(chargeText, "the plan as it was sent cannot be typed over").toHaveValue(sent);
  await review("plan-notes-open");

  await stage("Retry failed charges").click();
  await expect(stage("Retry failed charges").locator(".bg-waiting\\/30"), "the stage being noted is marked").toHaveCount(1);
  await expect(notesPanel.getByRole("button", { name: "Dictate", exact: true })).toBeVisible();
  await addNote("Retry failed charges", "Run this stage first.", "arrow");
  await expect(keycap, "once a note exists, sending it is the one keycap").toHaveText("Send 1 note to the CEO");
  await expect(send).toBeEnabled();
  await expect(notesPanel.getByText("The CEO revises the plan and proposes it again", { exact: true })).toBeVisible();
  await expect(notesPanel.getByRole("button", { name: "Approve plan", exact: true }), "Approve steps back to a quiet button").not.toHaveAttribute("data-keycap");

  await stage("Show the retry banner").focus();
  await page.keyboard.press("Enter");
  await addNote("Show the retry banner", "Hold until the retries pass review.");

  const twice = await chargeText.evaluate(wordCenter, "twice");
  await page.mouse.dblclick(twice.x, twice.y);
  await expect(card.locator("mark"), "the phrase being noted is marked").toHaveText("twice");
  await addNote("“twice”", "Two is enough.");

  const bannerText = card.getByRole("textbox", { name: "Show the retry banner instruction", exact: true });
  await bannerText.focus();
  await page.keyboard.press("Control+Home");
  for (let step = 0; step < 4; step += 1) await page.keyboard.press("Shift+ArrowRight");
  await expect(target).toHaveText("On “Show”");
  await page.keyboard.press("Enter");
  await addNote("“Show”", "Name the banner.");

  await picture.focus();
  await page.keyboard.press("ArrowRight");
  await expect(target).toHaveText("On App icon, middle");
  for (let step = 0; step < 6; step += 1) await page.keyboard.press("ArrowRight");
  for (let step = 0; step < 7; step += 1) await page.keyboard.press("ArrowUp");
  await expect(target).toHaveText("On App icon, top right");
  await expectMarkerAt(0.8, 0.15);
  await page.keyboard.press("Enter");
  await addNote("App icon, top right", "Put the badge here.");

  const pictureBox = await picture.boundingBox();
  await picture.click({ position: { x: pictureBox.width * 0.25, y: pictureBox.height * 0.75 } });
  await addNote("App icon, bottom left", "Not over the face.");
  await expect(notes).toHaveCount(6);
  await expect(keycap).toHaveText("Send 6 notes to the CEO");

  await noteBody(2).focus();
  await expect(card.locator("mark")).toHaveText("twice");
  await noteBody(0).focus();
  await expect(stage("Retry failed charges").locator(".bg-waiting\\/30")).toHaveCount(1);
  await expect(card.locator("mark"), "only the focused note's target is marked").toHaveCount(0);
  await noteBody(5).focus();
  await expectMarkerAt(0.25, 0.75);

  await notesPanel.getByRole("button", { name: "Edit note 2", exact: true }).click();
  const edited = notesPanel.getByRole("textbox", { name: "Note 2", exact: true });
  await expect(edited).toBeFocused();
  await expect(edited).toHaveValue("Hold until the retries pass review.");
  await edited.fill("Something else");
  await edited.press("Escape");
  await expect(notes.nth(1)).toContainText("Hold until the retries pass review.");
  await notesPanel.getByRole("button", { name: "Edit note 2", exact: true }).click();
  await edited.fill("Hold until review passes.");
  await edited.press("Enter");
  await expect(notes.nth(1)).toContainText("Hold until review passes.");
  await expect(noteBody(1)).toBeFocused();

  await notesPanel.getByRole("button", { name: "Remove note 4", exact: true }).click();
  await notesPanel.getByRole("button", { name: "Remove note 4", exact: true }).click();
  await expect(notes).toHaveCount(5);
  await expect(notesPanel.getByText("Name the banner.", { exact: true })).toHaveCount(0);

  await picture.focus();
  await page.keyboard.press("Enter");
  await field.fill("é".repeat(1025));
  await notesPanel.getByRole("alert").filter({ hasText: "That note is too long" }).waitFor();
  await field.press("Enter");
  await expect(notes, "a note over its limit is not added").toHaveCount(5);
  await field.fill("");

  await review("plan-note-phrase", () => noteBody(2).click());
  await review("plan-note-stage", () => noteBody(1).click());
  await review("plan-note-point", () => noteBody(3).click());

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(stage("Retry failed charges")).toHaveCSS("transition-duration", "0s");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  assert.equal(revisions().length, 0, "nothing is sent before Send notes");
  await send.click();
  await notesPanel.getByRole("status").filter({ hasText: "Notes sent to the CEO" }).waitFor();
  await expect(notesPanel.getByText("The CEO will propose again", { exact: true })).toBeVisible();
  await crew.getByRole("button", { name: "Command Center", exact: true }).waitFor(POLLED);
  await expect(notesPanel.getByRole("button", { name: /^Edit note/ }), "sent notes are a record").toHaveCount(0);
  await expect(notesPanel.getByRole("button", { name: "Approve plan", exact: true })).toHaveCount(0);
  const [revised] = revisions();
  assert.equal(revised.path, "/v2/portfolio/proposals/retry/revise");
  assert.match(revised.body.operation_id, OPERATION_ID);
  assert.equal(revised.body.revision, 1);
  const [lastPoint] = revised.body.notes.slice(-1);
  assert.ok(Math.abs(lastPoint.anchor.x - 0.25) < 0.01 && Math.abs(lastPoint.anchor.y - 0.75) < 0.01, "a point is where it was pressed");
  assert.deepEqual(revised.body.notes.slice(0, -1), [
    { anchor: { kind: "part", component_id: "stages", part_id: "charge" }, text: "Run this stage first." },
    { anchor: { kind: "part", component_id: "stages", part_id: "banner" }, text: "Hold until review passes." },
    { anchor: { kind: "phrase", component_id: "charge:0", start: 22, end: 27, quote: "twice" }, text: "Two is enough." },
    { anchor: { kind: "point", component_id: "banner:1", x: 0.8, y: 0.15 }, text: "Put the badge here." },
  ]);
  assert.deepEqual(lastPoint, { anchor: { kind: "point", component_id: "banner:1", x: lastPoint.anchor.x, y: lastPoint.anchor.y }, text: "Not over the face." });
  assert.equal(fixture.proposals.find((proposal) => proposal.id === "retry").state, "revising");
  const heldPictures = [];
  await page.route(PICTURE_ROUTE, (route) => void heldPictures.push(route));
  await page.setViewportSize(PHONE);
  await expect(crew).toHaveCount(0);
  await expect(card.getByRole("status").filter({ hasText: /^Loading$/ })).toBeVisible();
  assert.equal(await page.evaluate(hasLoaded), false, "a review waits while the redrawn card's picture is still on its way");
  await page.unroute(PICTURE_ROUTE);
  await Promise.all(heldPictures.map((route) => route.fallback()));
  await page.waitForFunction(hasLoaded);
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);
  await review("plan-notes-sent");

  propose("receipt", "Receipt banner", 1);
  await openCard("Receipt banner");
  await stage("Retry failed charges").click();
  await addNote("Retry failed charges", "Only after the bank answers.");
  fixture.proposals.find((proposal) => proposal.id === "receipt").revision = 2;
  await notesPanel.getByText("This plan changed after you opened it", { exact: true }).waitFor(POLLED);
  await expect(send).toBeDisabled();
  await expect(field, "nothing more is marked on a plan nobody sees").toHaveCount(0);
  await expect(stage("Retry failed charges"), "the stale plan takes no new marks").toHaveCount(0);
  assert.equal(revisions().length, 1, "notes on a changed plan are not sent");
  await review("plan-notes-changed");
  await settleProposal("receipt");

  propose("export", "Export retries", 1);
  await page.route("**/v2/portfolio/proposals/export/revise", (route) => {
    fixture.failedOnPurpose.add(route.request().url());
    return route.fulfill({ status: 409, json: { error: "the proposal changed since it was shown" } });
  });
  await openCard("Export retries");
  await stage("Show the retry banner").click();
  await addNote("Show the retry banner", "Keep it short.");
  await send.click();
  await notesPanel.getByText("This plan changed after you opened it", { exact: true }).waitFor();
  await expect(send).toBeDisabled();
  await expect(card.getByRole("alert"), "a refused revision is the plain line, not a failure").toHaveCount(0);
  await page.unroute("**/v2/portfolio/proposals/export/revise");
  await settleProposal("export");

  fixture.isServingRevisions = false;
  propose("audit", "Audit retries", 1);
  await openCard("Audit retries");
  await stage("Retry failed charges").click();
  await addNote("Retry failed charges", "Log each attempt.");
  await send.click();
  await notesPanel.getByText("Notes are not reported yet", { exact: true }).waitFor();
  await expect(send).toHaveCount(0);
  await expect(notesPanel.getByText("Log each attempt.", { exact: true }), "the owner's words stay on the card").toBeVisible();
  await expect(notesPanel.getByRole("button", { name: /^Edit note/ })).toHaveCount(0);
  await expect(notesPanel.locator("[data-keycap]")).toHaveText("Approve plan");
  await expect(card.getByRole("alert")).toHaveCount(0);
  await review("plan-notes-refused");
  await settleProposal("audit");

  propose("footer", "Footer retries");
  await openCard("Footer retries");
  await notesPanel.getByText("Notes are not reported yet", { exact: true }).waitFor();
  await expect(stage("Retry failed charges"), "a stage takes no note the engine cannot receive").toHaveCount(0);
  await expect(picture).toHaveCount(0);
  await expect(notesPanel.getByRole("textbox")).toHaveCount(0);
  await expect(send).toHaveCount(0);
  await expect(notesPanel.getByText("Your notes")).toHaveCount(0);
  await review("plan-notes-unserved");
  await notesPanel.getByRole("button", { name: "Approve plan", exact: true }).click();
  await notesPanel.getByRole("status").filter({ hasText: "Approved" }).waitFor();
  assert.deepEqual(
    requests.filter((request) => request.path === "/v2/portfolio/proposals/footer/approve").map((request) => request.body),
    [{}],
  );
  assert.deepEqual(
    revisions().map((request) => request.path),
    ["/v2/portfolio/proposals/retry/revise", "/v2/portfolio/proposals/audit/revise"],
    "only plans shown at their current revision were sent notes",
  );

  assert.deepEqual(errors, []);
  console.log(
    "Plan notes browser check passed against the fixture controller: a stage, a phrase and a point on a picture noted by pointer and by keyboard and added with the arrow or Enter, actions that name what they do, each marked while its note is focused, a note edited and one removed, a note over its limit refused, the notes sent once with the revision shown, a changed plan and a refused revision sending nothing, a route the engine does not serve leaving approve and decline, reduced motion, both themes at desktop and phone width.",
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, "plan-notes-failure.png") });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
