import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { chromium, expect, firefox, webkit } from "@playwright/test";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { fixtureRun, fixtureSchedule, isUnservedRoute, origin, serveSchedules } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const ENGINES = { chromium, firefox, webkit };
const engine = process.env.GOBLINS_TEST_ENGINE ?? "chromium";
assert.ok(Object.hasOwn(ENGINES, engine), `GOBLINS_TEST_ENGINE is one of ${Object.keys(ENGINES).join(", ")}`);
const output = process.env.GOBLINS_SCREENSHOT_DIR;
const ZONE = "America/Chicago";
const HOUR_MS = 60 * 60_000;
const shownTime = (at) => new Intl.DateTimeFormat("en-US", { year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit", timeZone: ZONE }).format(at);

const NIGHTLY_TIMING = { kind: "every", first_at_ms: Date.UTC(2026, 0, 1, 14, 0, 42, 500), interval_seconds: 86_400 };
const NIGHTLY_DUE = Date.UTC(2040, 0, 14, 14, 0);
const NIGHTLY_RAN = Date.UTC(2026, 11, 1, 14, 0);
const RELEASE_AT = Date.UTC(2026, 5, 1, 20, 0);
const MIGRATION_RAN = Date.UTC(2026, 11, 2, 9, 0);
const WEEKLY_AT = Date.UTC(2040, 0, 15, 14, 0);
const WEEKLY_ENTRY = "2040-01-15T08:00";
const RELEASE_AGAIN_AT = Date.UTC(2040, 1, 1, 15, 30);
const RELEASE_AGAIN_ENTRY = "2040-02-01T09:30";
const RESUME_REFUSAL = "schedule release-notes was set for a time that has passed; give it a new time before resuming";
const STALE_REFUSAL = "schedule nightly-audit changed since it was read; read it again before editing";

const schedulesOf = () => [
  fixtureSchedule("nightly-audit", "Nightly audit", {
    ask: "Audit the open pull requests",
    timing: NIGHTLY_TIMING,
    revision: 3,
    next_due_at_ms: NIGHTLY_DUE,
    last_run: fixtureRun(NIGHTLY_RAN, "handed", { missed_due_at_ms: [NIGHTLY_RAN - 24 * HOUR_MS, NIGHTLY_RAN], missed_count: 2 }),
  }),
  fixtureSchedule("release-notes", "Release notes", { ask: "Draft the release notes", timing: { kind: "once", at_ms: RELEASE_AT }, is_paused: true, next_due_at_ms: RELEASE_AT }),
  fixtureSchedule("migration-check", "Migration check", {
    timing: { kind: "every", first_at_ms: MIGRATION_RAN, interval_seconds: 5_400 },
    last_run: fixtureRun(MIGRATION_RAN, "uncertain", { settled_at_ms: null }),
  }),
];

const fixture = fixtureFor("ready");
const errors = [];
const browser = await ENGINES[engine].launch({ headless: true, executablePath: engine === "chromium" ? process.env.GOBLINS_TEST_CHROMIUM : undefined });
const context = await browser.newContext({ viewport: VIEWPORTS.desktop, serviceWorkers: "block", timezoneId: ZONE });
const page = await context.newPage();
page.on("pageerror", (error) => errors.push(error.message));
page.on("console", (message) => {
  const { url } = message.location();
  if (message.type() === "error" && !isUnservedRoute(url) && !fixture.failedOnPurpose.has(url)) errors.push(message.text());
});
await fixture.install(page);

const crew = page.getByRole("complementary", { name: "Crew" });
const launcher = page.locator('[data-feature="launcher"]');
const tile = page.locator('[data-feature="schedules"]');
const form = page.locator('[data-feature="schedule-form"]');
const button = (name) => tile.getByRole("button", { name, exact: true });
const field = (name) => form.getByLabel(name, { exact: true });
const row = (title) => tile.getByRole("group", { name: title, exact: true });
const sentTo = (address) => fixture.requests.filter((request) => request.path === address);
const lastSentTo = (address) => sentTo(address).at(-1)?.body;
const setTheme = (theme) => page.evaluate((value) => (value === "light" ? document.documentElement.setAttribute("data-theme", "light") : document.documentElement.removeAttribute("data-theme")), theme);
const settle = () =>
  page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().filter((animation) => animation instanceof CSSTransition).map((animation) => animation.finished.catch(() => {})));
  });
const pressWithKeyboard = async (locator) => {
  await locator.focus();
  await page.keyboard.press("Enter");
};
const typeWithKeyboard = async (locator, text) => {
  await locator.focus();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("Backspace");
  await page.keyboard.type(text);
};

function outsideViewport() {
  return [...document.querySelectorAll(".ui button, .ui input, .ui h1, .ui h2")]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.left < -1 || box.right > innerWidth + 1))
    .map(({ element }) => `${element.tagName.toLowerCase()}:${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 30)}`);
}

function smallTargets() {
  return [...document.querySelectorAll('[data-feature="schedules"] button')]
    .map((control) => ({ control, box: control.getBoundingClientRect() }))
    .filter(({ box }) => box.width > 0 && (box.width < 44 || box.height < 44))
    .map(({ control, box }) => `${control.getAttribute("aria-label") ?? control.textContent}:${Math.round(box.width)}x${Math.round(box.height)}`);
}

const review = async (name, redrawn = null) => {
  let shownWidth = "desktop";
  for (const theme of ["night", "light"]) {
    await setTheme(theme);
    for (const width of ["desktop", "phone"]) {
      await page.setViewportSize(VIEWPORTS[width]);
      await expect(crew).toHaveCount(width === "phone" ? 0 : 1);
      await tile.waitFor();
      if (redrawn && width !== shownWidth) {
        await expect(redrawn.view, "a tile drawn again at another width starts without what was open in it").toHaveCount(0);
        await redrawn.reopen();
      }
      shownWidth = width;
      await page.mouse.move(0, 0);
      await settle();
      const found = await page.evaluate(inspectUi);
      for (const [rule, offenders] of Object.entries(found)) assert.deepEqual(offenders, [], `${name} ${theme} ${width}: ${rule}`);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${name} ${theme} ${width}: no sideways scroll`);
      assert.deepEqual(await page.evaluate(outsideViewport), [], `${name} ${theme} ${width}: every control is on screen`);
      if (width === "phone") assert.deepEqual(await page.evaluate(smallTargets), [], `${name} ${theme}: touch targets are 44px`);
      if (output) {
        await mkdir(output, { recursive: true });
        await page.screenshot({ path: path.join(output, `${name}-${theme}-${width}-${engine}.png`), fullPage: true });
      }
    }
  }
  await setTheme("night");
  await page.setViewportSize(VIEWPORTS.desktop);
  await expect(crew).toHaveCount(1);
  if (redrawn) {
    await expect(redrawn.view).toHaveCount(0);
    await redrawn.reopen();
  }
};

const openNewForm = async () => {
  await pressWithKeyboard(button("New schedule"));
  await form.waitFor();
};

try {
  await page.goto(origin);
  await page.getByRole("textbox", { name: "Tell the CEO what to build", exact: true }).waitFor();
  await pressWithKeyboard(page.getByRole("button", { name: "New tile", exact: true }));
  await page.getByRole("textbox", { name: "Search", exact: true }).fill("schedules");
  await pressWithKeyboard(launcher.getByRole("button", { name: /^Schedules/ }));

  await tile.getByText("Schedules are not reported yet", { exact: true }).waitFor();
  await expect(tile.getByRole("button", { name: /^(New schedule|Pause|Resume|Edit|Remove|Retry)/ }), "schedules the engine does not report offer no control").toHaveCount(0);
  await review("schedules-unserved");

  serveSchedules(fixture, []);
  await tile.getByText("No schedules yet", { exact: true }).waitFor({ timeout: 10_000 });
  await expect(button("New schedule")).toBeVisible();

  fixture.schedules.list.push(...schedulesOf());
  await row("Nightly audit").waitFor({ timeout: 10_000 });
  await expect(tile.getByRole("group", { name: "Saved", exact: true }).getByRole("group"), "the list keeps the engine's order").toHaveCount(3);
  await expect(row("Nightly audit")).toContainText("Atlas, every day");
  await expect(row("Nightly audit")).toContainText(`Next due ${shownTime(NIGHTLY_DUE)}`);
  await expect(row("Nightly audit")).toContainText(`Handed to the CEO, due ${shownTime(NIGHTLY_RAN)}`);
  await expect(row("Nightly audit"), "missed due times are named with the one run that stood in for them").toContainText(
    `One run for 2 missed due times, ${shownTime(NIGHTLY_RAN - 24 * HOUR_MS)} to ${shownTime(NIGHTLY_RAN)}`,
  );
  await expect(row("Release notes")).toContainText("Atlas, once");
  await expect(row("Release notes")).toContainText("Paused");
  await expect(row("Release notes")).toContainText("Never run");
  await expect(row("Migration check")).toContainText("Atlas, every 90 minutes");
  await expect(row("Migration check"), "an uncertain hand-over is shown as uncertain").toContainText(`Uncertain and not repeated, due ${shownTime(MIGRATION_RAN)}`);
  await expect(tile.getByText("Audit the open pull requests"), "a row is the schedule's name and state, not its whole ask").toHaveCount(0);
  await review("schedules");

  await openNewForm();
  await expect(button("New schedule"), "the form takes the place of the key that opened it").toHaveCount(0);
  await expect(form.getByRole("button", { name: "Project: Atlas", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(form.getByRole("button", { name: "Repeats: Once", exact: true })).toHaveAttribute("aria-pressed", "true");
  await pressWithKeyboard(form.getByRole("button", { name: "Save", exact: true }));
  await expect(form.getByRole("alert")).toHaveText("Enter a title");
  assert.equal(sentTo("/v2/schedules").length, 0, "a draft refused in the page is never sent");
  await review("schedule-form", { view: form, reopen: openNewForm });

  await typeWithKeyboard(field("Title"), "Weekly report");
  await typeWithKeyboard(field("Ask"), "Write the weekly report from the merged quests");
  await pressWithKeyboard(form.getByRole("button", { name: "Project: Studio", exact: true }));
  await field("When").fill(WEEKLY_ENTRY);
  await pressWithKeyboard(form.getByRole("button", { name: "Repeats: Every week", exact: true }));
  await expect(form.getByRole("button", { name: "Repeats: Every week", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(form.getByRole("button", { name: "Repeats: Once", exact: true })).toHaveAttribute("aria-pressed", "false");

  fixture.schedules.isReplyLost = true;
  await pressWithKeyboard(form.getByRole("button", { name: "Save", exact: true }));
  await form.getByRole("alert").waitFor();
  await expect(form, "a save whose answer never arrived keeps the draft open").toBeVisible();
  await row("Weekly report").waitFor({ timeout: 10_000 });
  await pressWithKeyboard(form.getByRole("button", { name: "Save", exact: true }));
  await expect(form).toHaveCount(0);
  const creations = sentTo("/v2/schedules").map((request) => request.body);
  assert.equal(creations.length, 2);
  assert.match(creations[0].id, /^weekly-report-[0-9a-f]{8}$/);
  assert.equal(creations[1].id, creations[0].id, "a save pressed again names the same schedule, so an uncertain save is never a second schedule");
  assert.deepEqual(creations[1], {
    id: creations[0].id,
    project_id: "studio",
    title: "Weekly report",
    ask: "Write the weekly report from the merged quests",
    timing: { kind: "every", first_at_ms: WEEKLY_AT, interval_seconds: 604_800 },
  });
  await expect(row("Weekly report")).toHaveCount(1);
  await expect(row("Weekly report")).toContainText("Studio, every week");
  await expect(row("Weekly report")).toContainText(`Next due ${shownTime(WEEKLY_AT)}`);
  await expect(row("Weekly report")).toContainText("Never run");
  assert.equal(fixture.schedules.list.filter((schedule) => schedule.title === "Weekly report").length, 1);

  await pressWithKeyboard(button("Pause Nightly audit"));
  await expect(row("Nightly audit")).toContainText("Paused");
  assert.deepEqual(lastSentTo("/v2/schedules/nightly-audit/pause"), {});
  await expect(button("Pause Nightly audit")).toHaveCount(0);
  await pressWithKeyboard(button("Resume Nightly audit"));
  await expect(row("Nightly audit")).toContainText(`Next due ${shownTime(NIGHTLY_DUE)}`);
  assert.deepEqual(lastSentTo("/v2/schedules/nightly-audit/resume"), {});

  await pressWithKeyboard(button("Resume Release notes"));
  await expect(row("Release notes").getByRole("alert"), "the engine's refusal is shown in its own words on the schedule it refused").toHaveText(RESUME_REFUSAL);
  await expect(tile.getByRole("alert")).toHaveCount(1);
  await expect(row("Release notes")).toContainText("Paused");

  await pressWithKeyboard(button("Edit Release notes"));
  await form.waitFor();
  await expect(form).toHaveAccessibleName("Edit Release notes");
  await expect(field("Title")).toHaveValue("Release notes");
  await expect(field("Ask")).toHaveValue("Draft the release notes");
  await expect(field("When")).toHaveValue("2026-06-01T15:00");
  await typeWithKeyboard(field("Title"), "Release summary");
  await field("When").fill(RELEASE_AGAIN_ENTRY);
  await page.keyboard.press("Enter");
  await expect(form).toHaveCount(0);
  assert.deepEqual(lastSentTo("/v2/schedules/release-notes/edit"), {
    expected_revision: 1,
    project_id: "atlas",
    title: "Release summary",
    ask: "Draft the release notes",
    timing: { kind: "once", at_ms: RELEASE_AGAIN_AT },
  });
  await pressWithKeyboard(button("Resume Release summary"));
  await expect(row("Release summary")).toContainText(`Next due ${shownTime(RELEASE_AGAIN_AT)}`);
  await expect(tile.getByRole("alert")).toHaveCount(0);

  await pressWithKeyboard(button("Edit Nightly audit"));
  await form.waitFor();
  const nightly = fixture.schedules.list.find((schedule) => schedule.id === "nightly-audit");
  const openedAtRevision = nightly.revision;
  nightly.revision += 1;
  await typeWithKeyboard(field("Title"), "Morning audit");
  await pressWithKeyboard(form.getByRole("button", { name: "Save", exact: true }));
  await expect(form.getByRole("alert"), "an edit made from a schedule that has since changed is refused, not merged").toHaveText(STALE_REFUSAL);
  assert.equal(lastSentTo("/v2/schedules/nightly-audit/edit").expected_revision, openedAtRevision);
  assert.equal(nightly.title, "Nightly audit");
  await pressWithKeyboard(form.getByRole("button", { name: "Cancel", exact: true }));
  await expect(form).toHaveCount(0);
  await pressWithKeyboard(button("Edit Nightly audit"));
  await typeWithKeyboard(field("Title"), "Morning audit");
  await pressWithKeyboard(form.getByRole("button", { name: "Save", exact: true }));
  await expect(form).toHaveCount(0);
  assert.deepEqual(lastSentTo("/v2/schedules/nightly-audit/edit"), {
    expected_revision: openedAtRevision + 1,
    project_id: "atlas",
    title: "Morning audit",
    ask: "Audit the open pull requests",
    timing: NIGHTLY_TIMING,
  });
  await expect(row("Morning audit"), "an edit that leaves the time alone keeps the next due time").toContainText(`Next due ${shownTime(NIGHTLY_DUE)}`);

  await pressWithKeyboard(button("Remove Migration check"));
  await expect(row("Migration check")).toBeVisible();
  assert.equal(sentTo("/v2/schedules/migration-check/delete").length, 0, "the first press only arms the removal");
  await page.keyboard.press("Enter");
  await expect(row("Migration check")).toHaveCount(0);
  assert.deepEqual(lastSentTo("/v2/schedules/migration-check/delete"), {});
  assert.ok(!fixture.schedules.list.some((schedule) => schedule.id === "migration-check"));

  fixture.schedules.list.find((schedule) => schedule.id === "nightly-audit").last_run = fixtureRun(NIGHTLY_RAN + 24 * HOUR_MS, "in_progress");
  await expect(row("Morning audit")).toContainText("With the CEO now", { timeout: 10_000 });
  await pressWithKeyboard(button("Remove Morning audit"));
  await page.keyboard.press("Enter");
  await expect(row("Morning audit")).toHaveCount(0);
  await expect(tile.getByText("Morning audit was removed while the CEO had its ask", { exact: true })).toBeVisible();

  fixture.isOffline = true;
  const failure = tile.getByRole("alert");
  await failure.waitFor({ timeout: 20_000 });
  await expect(row("Weekly report"), "a failed read keeps the last list on screen").toBeVisible();
  fixture.isOffline = false;
  await failure.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(failure).toHaveCount(0);

  assert.deepEqual(errors, []);
  console.log(
    `Schedules browser check passed in ${engine} against the fixture controller: not reported yet with no control, an empty list, each schedule with its next due time, last result and missed due times in the owner's time zone, an uncertain hand-over shown as uncertain, a draft refused in the page, a recurring schedule created for a named project, a save whose answer was lost shown and saved once, pause and resume, the engine's refusal on its own schedule, an edit with the revision it was made from, a stale edit refused, a time left alone kept to the millisecond, a two-press removal, a removal while the CEO had the ask, a failed read, keyboard, both themes at desktop and phone width.`,
  );
} catch (error) {
  if (output) {
    await mkdir(output, { recursive: true });
    await page.screenshot({ path: path.join(output, `schedules-failure-${engine}.png`) });
  }
  console.error(await page.locator("body").innerText());
  throw error;
} finally {
  await browser.close();
}
