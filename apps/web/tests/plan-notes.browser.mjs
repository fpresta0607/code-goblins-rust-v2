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
const send = notesPanel.getByRole("button", { name: "Send", exact: true });
const approve = notesPanel.getByRole("button", { name: "Approve", exact: true });
const decline = notesPanel.getByRole("button", { name: "Decline", exact: true });
const keycap = notesPanel.locator("[data-keycap]");
const planDocument = card.locator("article");
const planNumbers = planDocument.getByRole("button", { name: /^Note \d+$/ });
const planNumber = (number) => planDocument.getByRole("button", { name: `Note ${number}`, exact: true });
const writingNumber = (number) => planDocument.getByRole("img", { name: `Note ${number}`, exact: true });
const pointOf = (number) => planNumber(number).locator("xpath=..");
const writingPointOf = (number) => writingNumber(number).locator("xpath=../..");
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

function wordBox(textField, word) {
  const walker = document.createTreeWalker(textField.previousElementSibling, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const start = node.textContent.indexOf(word);
    if (start < 0) continue;
    const range = document.createRange();
    range.setStart(node, start);
    range.setEnd(node, start + word.length);
    const { x, y, width, height } = range.getBoundingClientRect();
    return { x, y, width, height };
  }
  return null;
}

const middleOf = (box) => ({ x: box.x + box.width / 2, y: box.y + box.height / 2 });

const expectAfterWord = async (number, textField, word) => {
  const [placed, words] = await Promise.all([planNumber(number).boundingBox(), textField.evaluate(wordBox, word)]);
  assert.ok(placed.x >= words.x + words.width - 1, `note ${number} sits after "${word}"`);
  assert.ok(Math.abs(middleOf(placed).y - middleOf(words).y) < words.height, `note ${number} sits on the line of "${word}"`);
};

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

const expectMarkerAt = async (marker, x, y) => {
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
  await expect(keycap, "with nothing noted, Approve is the keycap").toHaveText("Approve");
  await expect(keycap).toBeEnabled();
  await expect(keycap).toHaveAttribute("aria-description", "The CEO starts the plan as written");
  await expect(notesPanel.getByText("The CEO starts the plan as written", { exact: true })).toBeVisible();
  await expect(decline).toBeEnabled();
  await decline.hover();
  await expect(notesPanel.getByText("The CEO drops the plan", { exact: true }), "each action says what it does to the plan").toBeVisible();
  await page.mouse.move(0, 0);
  await expect(planNumbers, "nothing noted, so no numbers in the plan").toHaveCount(0);
  for (const name of ["Retry failed charges instruction", "Show the retry banner instruction"]) await expect(card.getByRole("textbox", { name, exact: true })).toHaveAttribute("aria-readonly", "true");
  const chargeText = card.getByRole("textbox", { name: "Retry failed charges instruction", exact: true });
  const bannerText = card.getByRole("textbox", { name: "Show the retry banner instruction", exact: true });
  const sent = await chargeText.inputValue();
  await chargeText.focus();
  await page.keyboard.type("x");
  await page.keyboard.press("Backspace");
  await expect(chargeText, "the plan as it was sent cannot be typed over").toHaveValue(sent);
  await review("plan-notes-open");

  await stage("Retry failed charges").click();
  await expect(stage("Retry failed charges").locator(".bg-waiting\\/30"), "the stage being noted is marked").toHaveCount(1);
  await expect(writingNumber(1), "the mark being written wears the next number").toBeVisible();
  await expect(notesPanel.getByRole("button", { name: "Dictate", exact: true })).toBeVisible();
  await addNote("Retry failed charges", "Run this stage first.", "arrow");
  await expect(stage("Retry failed charges"), "after Add the cursor returns to where the mark was made").toBeFocused();
  await expect(keycap, "once a note exists, Send is the one action").toHaveText("Send");
  await expect(send).toBeEnabled();
  await expect(send).toHaveAttribute("aria-description", "The CEO revises the plan and proposes it again");
  await expect(notesPanel.getByText("The CEO revises the plan and proposes it again", { exact: true })).toBeVisible();
  await expect(approve, "sending the notes is the answer, so Approve is gone").toHaveCount(0);
  await expect(decline, "and so is Decline").toHaveCount(0);
  const [stageBox, stageNumberBox] = await Promise.all([stage("Retry failed charges").boundingBox(), planNumber(1).boundingBox()]);
  assert.ok(stageNumberBox.x >= stageBox.x + stageBox.width - 1 && stageNumberBox.y < stageBox.y + stageBox.height, "a stage's note number sits on the stage");

  await stage("Show the retry banner").focus();
  await page.keyboard.press("Enter");
  await addNote("Show the retry banner", "Hold until the retries pass review.");
  await expect(stage("Show the retry banner")).toBeFocused();

  const twice = middleOf(await chargeText.evaluate(wordBox, "twice"));
  await page.mouse.dblclick(twice.x, twice.y);
  await expect(card.locator("mark"), "the phrase being noted is marked").toHaveText("twice");
  await expect(writingNumber(3)).toBeVisible();
  await addNote("“twice”", "Two is enough.");
  await expect(chargeText).toBeFocused();
  await expectAfterWord(3, chargeText, "twice");

  await bannerText.focus();
  await page.keyboard.press("Control+Home");
  for (let step = 0; step < 4; step += 1) await page.keyboard.press("Shift+ArrowRight");
  await expect(target).toHaveText("On “Show”");
  await expect(bannerText, "the cursor stays in the text while the selection grows").toBeFocused();
  await page.keyboard.press("Enter");
  await addNote("“Show”", "Name the banner.");
  await expect(bannerText).toBeFocused();
  await expectAfterWord(4, bannerText, "Show");

  await picture.focus();
  await page.keyboard.press("ArrowRight");
  await expect(target).toHaveText("On App icon, middle");
  for (let step = 0; step < 6; step += 1) await page.keyboard.press("ArrowRight");
  for (let step = 0; step < 7; step += 1) await page.keyboard.press("ArrowUp");
  await expect(target).toHaveText("On App icon, top right");
  await expectMarkerAt(writingPointOf(5), 0.8, 0.15);
  await page.keyboard.press("Enter");
  await addNote("App icon, top right", "Put the badge here.");
  await expect(picture).toBeFocused();

  const pictureBox = await picture.boundingBox();
  await picture.click({ position: { x: pictureBox.width * 0.25, y: pictureBox.height * 0.75 } });
  await addNote("App icon, bottom left", "Not over the face.");
  await expect(picture).toBeFocused();
  await expect(notes).toHaveCount(6);
  await expect(keycap).toHaveText("Send");
  await expect(planNumbers, "every note shows its number at once").toHaveCount(6);
  await expectMarkerAt(pointOf(5), 0.8, 0.15);
  await expectMarkerAt(pointOf(6), 0.25, 0.75);
  const [spot, cornerNumber] = await Promise.all([pointOf(6).boundingBox(), planNumber(6).boundingBox()]);
  assert.ok(cornerNumber.x >= spot.x + spot.width - 1 && cornerNumber.y + cornerNumber.height <= spot.y + 1, "a point's number sits on the corner of its square, leaving the spot clear");

  await noteBody(2).focus();
  await expect(planNumber(3), "pressing a note shows its mark").toHaveAttribute("aria-current", "true");
  await expect(card.locator("mark")).toHaveText(["twice", "Show"]);
  await planNumber(2).click();
  await expect(noteBody(1), "a number in the plan goes to its note").toBeFocused();
  await expect(planNumber(2)).toHaveAttribute("aria-current", "true");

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
  await expect(planNumbers, "removing a note renumbers the plan").toHaveCount(5);
  await expect(card.locator("mark")).toHaveText(["twice"]);
  await expectMarkerAt(pointOf(4), 0.8, 0.15);
  await expectMarkerAt(pointOf(5), 0.25, 0.75);

  await chargeText.focus();
  await page.keyboard.press("Control+Home");
  for (let step = 0; step < 22; step += 1) await page.keyboard.press("ArrowRight");
  for (let step = 0; step < 14; step += 1) await page.keyboard.press("Shift+ArrowRight");
  await expect(target, "a selection across a number reads as the plan's own words").toHaveText("On “twice, then”");
  await page.keyboard.press("Enter");
  await addNote("“twice, then”", "Wait a day between them.");
  await expect(card.locator("mark.bg-waiting\\/40"), "words two notes share are marked twice").toHaveText("twice");
  await expectAfterWord(3, chargeText, "twice");
  await expectAfterWord(6, chargeText, "then");
  const [first, second] = await Promise.all([planNumber(3).boundingBox(), planNumber(6).boundingBox()]);
  assert.ok(first.x + first.width <= second.x, "overlapping notes keep both numbers readable");

  await picture.focus();
  await page.keyboard.press("Enter");
  await field.fill("é".repeat(1025));
  await notesPanel.getByRole("alert").filter({ hasText: "That note is too long" }).waitFor();
  await field.press("Enter");
  await expect(notes, "a note over its limit is not added").toHaveCount(6);
  await field.fill("");

  await review("plan-note-phrase", () => noteBody(2).click());
  await review("plan-note-stage", () => noteBody(1).click());
  await review("plan-note-point", () => noteBody(3).click());

  await page.setViewportSize(PHONE);
  await expect(crew).toHaveCount(0);
  await page.waitForFunction(hasLoaded);
  await planNumber(2).click();
  await expect(noteBody(1), "on a phone a number goes down to its note").toBeFocused();
  await expect(noteBody(1)).toBeInViewport();
  await page.setViewportSize(DESKTOP);
  await expect(crew).toHaveCount(1);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(stage("Retry failed charges")).toHaveCSS("transition-duration", "0s");
  await page.emulateMedia({ reducedMotion: "no-preference" });

  assert.equal(revisions().length, 0, "nothing is sent before Send notes");
  await send.click();
  await notesPanel.getByRole("status").filter({ hasText: "Notes sent to the CEO" }).waitFor();
  await expect(notesPanel.getByText("The CEO will propose again", { exact: true })).toBeVisible();
  await crew.getByRole("button", { name: "Command Center", exact: true }).waitFor(POLLED);
  await expect(notesPanel.getByRole("button", { name: /^Edit note/ }), "sent notes are a record").toHaveCount(0);
  await expect(approve).toHaveCount(0);
  const [revised] = revisions();
  assert.equal(revised.path, "/v2/portfolio/proposals/retry/revise");
  assert.match(revised.body.operation_id, OPERATION_ID);
  assert.equal(revised.body.revision, 1);
  const lastPoint = revised.body.notes[4];
  assert.ok(Math.abs(lastPoint.anchor.x - 0.25) < 0.01 && Math.abs(lastPoint.anchor.y - 0.75) < 0.01, "a point is where it was pressed");
  assert.deepEqual(revised.body.notes.slice(0, 4), [
    { anchor: { kind: "part", component_id: "stages", part_id: "charge" }, text: "Run this stage first." },
    { anchor: { kind: "part", component_id: "stages", part_id: "banner" }, text: "Hold until review passes." },
    { anchor: { kind: "phrase", component_id: "charge:0", start: 22, end: 27, quote: "twice" }, text: "Two is enough." },
    { anchor: { kind: "point", component_id: "banner:1", x: 0.8, y: 0.15 }, text: "Put the badge here." },
  ]);
  assert.deepEqual(revised.body.notes[5], { anchor: { kind: "phrase", component_id: "charge:0", start: 22, end: 33, quote: "twice, then" }, text: "Wait a day between them." });
  assert.deepEqual(lastPoint, { anchor: { kind: "point", component_id: "banner:1", x: lastPoint.anchor.x, y: lastPoint.anchor.y }, text: "Not over the face." });
  assert.equal(fixture.proposals.find((proposal) => proposal.id === "retry").state, "revising");
  for (const reducedMotion of ["no-preference", "reduce"]) {
    await page.emulateMedia({ reducedMotion });
    const heldPictures = [];
    await page.route(PICTURE_ROUTE, (route) => void heldPictures.push(route));
    await page.setViewportSize(PHONE);
    await expect(crew).toHaveCount(0);
    const loading = card.getByRole("status").filter({ hasText: /^Loading$/ });
    await expect(loading).toBeVisible();
    if (reducedMotion === "reduce") assert.equal(await loading.evaluate((line) => line.getAnimations({ subtree: true }).length), 0);
    assert.equal(await page.evaluate(hasLoaded), false, "a review waits while the redrawn card's picture is still on its way");
    await page.unroute(PICTURE_ROUTE);
    await Promise.all(heldPictures.map((route) => route.fallback()));
    await page.waitForFunction(hasLoaded);
    await page.setViewportSize(DESKTOP);
    await expect(crew).toHaveCount(1);
    await page.waitForFunction(hasLoaded);
  }
  await page.emulateMedia({ reducedMotion: "no-preference" });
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
  await expect(notesPanel.locator("[data-keycap]")).toHaveText("Approve");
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
  await approve.click();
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
    "Plan notes browser check passed against the fixture controller: a stage, a phrase and a point on a picture noted by pointer and by keyboard and added with the arrow or Enter, Approve and Decline until a note exists and then Send alone, every mark numbered as in the list with the number going to its note, the cursor in the note field after each way of marking and back where the mark was made after Add, overlapping phrases, a note edited and one removed, a note over its limit refused, the notes sent once with the revision shown, a changed plan and a refused revision sending nothing, a route the engine does not serve leaving approve and decline, reduced motion, both themes at desktop and phone width.",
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
