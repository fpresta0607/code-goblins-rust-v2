import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { chromium } from "@playwright/test";
import { lintDirectories } from "../src/design-lint.ts";
import { DECISIONS, OWNER_FEATURES, STEPS, TILES } from "../src/design-review.ts";
import { FEATURES, THEMES, WIDTHS } from "../src/feature-map.ts";
import { THEME_STORAGE_KEY } from "../src/theme.ts";
import { fixtureFor, VIEWPORTS } from "./feature-driver.mjs";
import { budgetCard, elicitationCard, keyCard, origin, signInCard } from "./fixture-controller.mjs";
import { inspectUi } from "./inspect-ui.mjs";

const OUTPUT = path.join(process.env.GOBLINS_SCREENSHOT_DIR ?? os.tmpdir(), "design-review");
const DESIGN = await readFile(new URL("../../../DESIGN.md", import.meta.url), "utf8");
const REFERENCES = Object.fromEntries([...DESIGN.matchAll(/\[([^\]]+)\]\((https:\/\/mobbin.com\/screens\/[^)]+)\)/g)].map(([, name, url]) => [name, url]));
const PATTERNS = {
  home: ["Claude home", "Greeting over one composer, with plain navigation to the side", "Claude centers the field. Home keeps its width independent of the artwork and moves the crew above it on phones."],
  rows: ["Cursor agents", "Quiet rows with a single state and subordinate detail", "Cursor separates status from secondary text. The crew uses a trailing mark and keeps the repository below the quest."],
  workbench: ["Cursor workbench", "Compact header above one work area", "Cursor keeps navigation to one thin line. Tile titles and actions share that line, with no tab dock."],
  code: ["Bolt.new", "Chat beside the document or code, one pane on a phone", "Bolt.new leaves the document beside chat. Files, Git and terminal use an opaque reading area inside the right pane."],
  preview: ["Lindy", "Chat beside the working area, one pane on a phone", "Lindy separates conversation from work. The preview and tool lists use the same split and take the full pane on phones."],
  activity: ["Replit agent", "Tool activity folds into a single line in the stream", "Replit collapses work to an action row. The goblin stream keeps tool names inline and expands details in place."],
  decision: ["Productboard", "One contained decision and a clear next action in Command Center", "Productboard keeps choices and submit together above chat. Command Center groups them in its own pane so chat stays clear."],
  parallel: ["Cloudflare AI Playground", "Equal treatment for work shown side by side", "Cloudflare uses peer columns. Crew gives each agent the same square and wraps the grid on phones."],
};
const TIER_POLICY = JSON.parse(await readFile(new URL("../../../crates/goblins-core/policy/tiers.json", import.meta.url), "utf8"));
const EXTRA = {
  "unreadable-budget": () => ({ kind: "budget_spent", id: "incomplete" }),
  "unreadable-key": () => ({ kind: "key", id: "incomplete" }),
  "unreadable-sign-in": () => ({ kind: "sign_in", id: "incomplete" }),
  "unreadable-unknown": () => ({ kind: "unknown" }),
  not_signed_in: () => signInCard("codex", "Codex"),
  project_secret: () => keyCard("project", { kind: "project_secret", variable: "IMAGE_SOURCE", agent_ids: ["pi"] }),
  address: () => elicitationCard("address", { kind: "address", host: "login.example", url: "https://login.example/" }, { message: "Open the sign-in page" }),
  cancelled: () => ({ kind: "ceo_stopped", id: "cancelled", state: "cancelled", created_at_ms: 1 }),
  uncertain: () => ({ kind: "ceo_stopped", id: "uncertain", state: "uncertain", created_at_ms: 1 }),
};
const CONTROL_FIX = "1f35bfb10a2deb13b32ce5514824ff06e78ab1ad";
const LAYOUT_FIX = "a7d42c8ba21a2df90955e7cb04256905de722ca1";
const EMPTY_FIX = "a647e4a78722339c50b8b2dbbb08480c5a35084e";
const MOTION_FIX = "683bd268c4e26f67ba42eb1b1aceda144055298a";
const BUDGET_FIX = "c8797542ac65ca4b75bf849abb3a00e37542aff2";
const BROWSER_SETUP = {
  "Setup: herdr core and browser missing": { meter: "0 of 2 ready", primary: "Download" },
  "Setup: browser digest mismatch": { meter: "0 of 1 ready", primary: "Download" },
  "Setup: computer ready": { meter: "3 of 3 ready", primary: "Continue" },
};
const EMPTY_ACTIONS = {
  "Decisions wait here": "Open crew",
  "Files open here": "Find file",
  "Diffs show here": "Open change",
  "Changes show here": "Open files",
  "Your CEO answers here": "Ask CEO",
  "Replies show here": "Message goblin",
  "Keys live here": "Open agents",
  "Playbooks save here": "New quest",
};
const ROUTED = {
  "Motion: sign-in link transitions color or shadow": {
    owner: "B04",
    source: "apps/web/src/ui/cards/sign-in-link-row.tsx:29",
    rule: "DESIGN.md:144 permits only transform and opacity transitions",
  },
  "Phone card gallery overflows the viewport": {
    owner: "permission modes",
    source: "apps/web/src/gallery/cards-section.tsx:23,34,41,68,84,91-92",
    rule: "DESIGN.md:64,80 requires one focused phone pane and tiles that reflow",
  },
  "Run and Skip omit the working folder and chat grant": {
    owner: "permission modes",
    source: "apps/web/src/shell/permission-decision-card.tsx:17,24-33",
    rule: "DESIGN.md:44 requires the working folder and Allow once, Allow in this chat or Decline",
  },
  "The gate and commit omit change size, checks and evidence": {
    owner: "merge review integration",
    source: "apps/web/src/shell/event-decision-card.tsx:33-35, apps/web/src/ui/cards/review-card.tsx:28-31, apps/web/src/owner-cards-api.ts:95",
    rule: "DESIGN.md:44 requires checks, size and evidence before Merge or Send back",
  },
};
const rows = [];
const failures = [];

function comparison(surface) {
  if (/^settings \/ Usage/.test(surface)) return "preview";
  if (/^frames \/ (Sidebar|Every)/.test(surface)) return "rows";
  if (/^frames \/ Dialogue|^scenes \/ (Command Center|Review a plan|The CEO proposes|First)/.test(surface)) return "decision";
  if (/^scenes \/ Home/.test(surface)) return "home";
  if (/^(crew$|tile-swap)|Crew tile/.test(surface)) return "parallel";
  if (/card|^notice-|^plan-|^question-|command-center|^tour|^first-run|^sign-in|^whats-new|^alert|^away-(report|change)|^cards|^plans|^merge-train/i.test(surface)) return "decision";
  if (/^(git|file|artifact|terminal|pull-request)/.test(surface)) return "code";
  if (/^(browser|connections?|usage)/.test(surface)) return "preview";
  if (/^(goblin|ceo|stream|working|message|show|drawing|component)/.test(surface)) return "activity";
  if (/^(crew-|sidebar|quest|help-idea)/.test(surface)) return "rows";
  if (/^(home|away|composer|wall)/.test(surface)) return "home";
  return "workbench";
}

function record(surface, route, theme, width, state, image, issues, actions, controls) {
  const feature = (routes.get(surface) ?? surface).replace(/^launcher-/, "");
  const [reference, pattern, comparisonNote] = PATTERNS[comparison(feature)];
  const setup = BROWSER_SETUP[state.split(" / ")[0]];
  const expected = ({
    "review-card": "Checks, change size and evidence before Merge or Send back",
    "notice-stopped": "Stopped turn with a way back to the CEO",
    "notice-shipped": "Finished quest with a way to open it",
    "notice-update": "Version and a route to About",
  })[feature] ?? TILES[feature] ?? DECISIONS[feature.replace(/-card.*$/, "")] ?? (setup
    ? `First-run meter shows ${setup.meter} with ${setup.primary} as the only primary action (DESIGN.md lines 63 and 87)`
    : pattern);
  assert.ok(REFERENCES[reference], reference);
  const row = { surface, route, theme, width: VIEWPORTS[width].width, state, reference, url: REFERENCES[reference], pattern, comparisonNote, expected, retestImage: image };
  const fixes = [];
  if (feature === OWNER_FEATURES.budget_spent && !issues.includes("Open quest must be the only primary action")) {
    fixes.push(["Open quest lacked the primary keycap on the spent-budget card", BUDGET_FIX]);
  }
  if (/^scenes \/ (Command Center|Review a plan|The CEO proposes)/.test(surface)) fixes.push(["The CEO chat repeated the sidebar's Command Center button", "4cae6bfcd5bcb6373b938deddfb361b12f99095a"]);
  if (width === "phone" && surface.startsWith("plans / Stages")) fixes.push(["The model name reached the next stage portrait", "b17cae94652f69e328df36ea7a51e68fff0658bf"]);
  if (width === "phone" && surface.startsWith("scenes /")) fixes.push(["Desktop navigation crowded the active pane out of the phone example", "462e9079a9cf33be0e2e17db1c755fa10c71214d"]);
  if (state.startsWith("Quests: no quests")) fixes.push(["The empty Quests example omitted New quest", "462e9079a9cf33be0e2e17db1c755fa10c71214d"]);
  if (surface === "crew-faces") {
    fixes.push(["The crew row appeared below the phone composer", "328efabd659cc29fb8a184a2e020cc0632d9cd9d"]);
    fixes.push(["Portrait buttons lacked hover names", "328efabd659cc29fb8a184a2e020cc0632d9cd9d"]);
  }
  if (surface === "alert" && !issues.includes("Alert competes with Send")) fixes.push(["Open competed with the composer's primary action", LAYOUT_FIX]);
  if (["tour-offer", "tour"].includes(surface)) fixes.push(["Tour followed the home composer", LAYOUT_FIX]);
  if (surface.startsWith("empty / Setting row") && state.startsWith("Setting:")) fixes.push(["Quiet shows had no tooltip", LAYOUT_FIX]);
  if (width === "phone" && (/^tiles \/ (?!Crew tile: forty)/.test(surface) || surface.startsWith("plans / Radar"))) {
    fixes.push(["Fixed example width exceeded the gallery column", LAYOUT_FIX]);
  }
  if (width === "phone" && surface.startsWith("stream / Numbers")) fixes.push(["The bar chart widened the entire stream column", "ce88316250a92c2fbc59d7b7afb0f510d0fd2878"]);
  if (surface === "home" && !state.includes("reduced") && !issues.includes("Button transitions color")) fixes.push(["Navigation and icon buttons animated color changes", CONTROL_FIX]);
  for (const [title, label] of Object.entries(actions)) {
    if (label === EMPTY_ACTIONS[title]) fixes.push([`No next action in empty panel: ${title}`, EMPTY_FIX]);
  }
  if (!state.includes("reduced")) {
    for (const control of controls) fixes.push([`Motion: ${control} transitions color or shadow`, MOTION_FIX]);
  }
  for (const [finding, fixCommit] of fixes) rows.push({ ...row, finding, status: "fixed", fixCommit });
  for (const finding of issues) {
    const routed = ROUTED[finding];
    rows.push({ ...row, finding, status: routed ? "routed" : "open", ...routed, fixCommit: null });
    if (!routed) failures.push(`${surface} ${width} ${theme} ${finding}`);
  }
  if (!issues.length && !fixes.length) rows.push({ ...row, finding: "No discrepancy observed", status: "reviewed", fixCommit: null });
}

function reviewChecks(root) {
  const issues = [];
  const actions = {};
  const controls = new Set();
  const primary = new Set();
  for (const key of root.querySelectorAll('[data-keycap]:not([aria-label^="Command Center,"])')) {
    const view = key.closest('[data-tile-id], [data-feature="ceo"], dialog, [role="dialog"]') ?? root;
    if (primary.has(view)) issues.push("Multiple primary actions in one pane");
    primary.add(view);
  }
  for (const control of root.querySelectorAll("button, button span, button i")) {
    const style = getComputedStyle(control);
    if (style.transitionDuration !== "0s" && style.transitionProperty.split(", ").some((property) => property === "all" || property.endsWith("color"))) issues.push("Button transitions color");
  }
  for (const button of root.querySelectorAll("button")) {
    if (!button.textContent.trim() && (button.querySelector("svg") || button.closest('[data-feature="crew-faces"]')) && !button.title) issues.push(`Missing tooltip: ${button.getAttribute("aria-label")}`);
  }
  for (const element of root.querySelectorAll(".glyph-key, .stage-line, .stage-rail, .tile-divider, [data-feature=sign-in-link] a")) {
    const style = getComputedStyle(element);
    const name = element.matches("a") ? "sign-in link" : [...element.classList].find((name) => ["glyph-key", "stage-line", "stage-rail", "tile-divider"].includes(name));
    if (style.transitionDuration !== "0s" && /all|color|shadow/.test(style.transitionProperty)) issues.push(`Motion: ${name} transitions color or shadow`);
    else if (name !== "sign-in link") controls.add(name);
  }
  const faces = root.querySelector('[data-feature="crew-faces"]');
  const composer = root.querySelector('[data-feature="home"] [data-feature="composer"]');
  if (faces && composer && faces.getBoundingClientRect().bottom > composer.getBoundingClientRect().top) issues.push("Crew follows the home composer");
  if (root.querySelector('[data-feature="alert"] [data-keycap]')) issues.push("Alert competes with Send");
  const budget = root.querySelector('[data-feature="budget-card"]');
  if (budget) {
    const actions = budget.querySelectorAll("button:not([data-pager])");
    if (actions.length !== 1 || !actions[0].hasAttribute("data-keycap") || actions[0].textContent.trim() !== "Open quest") issues.push("Open quest must be the only primary action");
  }
  const permission = root.querySelector('[data-feature="permission-card"]');
  if (permission && !permission.textContent.includes("Allow in this chat")) issues.push("Run and Skip omit the working folder and chat grant");
  const review = root.querySelector('[data-feature="review-card"]');
  if (review && review.textContent.includes("Verified by") && !/files? changed|lines? changed/.test(review.textContent)) issues.push("The gate and commit omit change size, checks and evidence");
  for (const panel of root.querySelectorAll('[data-feature="empty-state"]')) {
    const title = panel.querySelector("h3").textContent;
    const buttons = panel.querySelectorAll(":scope > button");
    if (buttons.length !== 1) issues.push("Expected one next action in empty panel: " + title);
    else actions[title] = buttons[0].textContent.trim();
  }
  if (matchMedia("(prefers-reduced-motion: reduce)").matches && root.getAnimations({ subtree: true }).some((animation) => animation.playState === "running")) issues.push("Motion under reduced motion");
  return { issues, actions, controls: [...controls] };
}

async function capture(page, target, surface, route, theme, width, state, gallery) {
  const image = gallery?.image ?? `${surface}-${width}-${theme}${state.includes("keyboard") ? "-focus" : ""}.png`;
  await target.evaluate((element) => element.setAttribute("data-review-target", ""));
  const checks = await page.evaluate(inspectUi, "[data-review-target]");
  await target.evaluate((element) => element.removeAttribute("data-review-target"));
  const { issues, actions, controls } = await target.evaluate(reviewChecks);
  for (const [rule, found] of Object.entries(checks)) issues.push(...found.map((item) => `${rule}: ${item}`));
  for (const [title, label] of Object.entries(actions)) {
    if (!label || label.split(/\s+/).length > 2 || (EMPTY_ACTIONS[title] && label !== EMPTY_ACTIONS[title])) issues.push(`Unexpected next action for ${title}: ${label}`);
  }
  if (gallery && gallery.clip.x + gallery.clip.width > VIEWPORTS[width].width + 1) {
    issues.push(surface.startsWith("cards /") && width === "phone" ? "Phone card gallery overflows the viewport" : "Gallery group overflows the viewport");
  }
  if (!gallery) await page.screenshot({ path: path.join(OUTPUT, image), animations: "disabled" });
  record(surface, route, theme, width, state, image, [...new Set(issues)], actions, controls);
}

async function openPage(browser, fixture, width, theme, address = "") {
  const page = await browser.newPage({
    viewport: VIEWPORTS[width],
    hasTouch: width === "phone",
    serviceWorkers: "block",
    storageState: { cookies: [], origins: [{ origin, localStorage: [{ name: THEME_STORAGE_KEY, value: theme }] }] },
  });
  page.setDefaultTimeout(20000);
  page.on("pageerror", (error) => failures.push(error.name));
  await fixture.install(page);
  await page.goto(origin + "/" + address);
  return page;
}

async function settle(page, theme) {
  await page.evaluate(() => document.fonts.ready);
  assert.equal(await page.evaluate(() => document.documentElement.dataset.theme ?? "night"), theme);
}

async function reach(page, steps, width) {
  for (const step of steps) {
    if (step.kind === "type") {
      const field = page.getByRole("textbox", { name: step.field, exact: true });
      await field.fill(step.text);
      if (step.isSent) await field.press("Enter");
      continue;
    }
    assert.equal(step.kind, "press");
    const scope = step.within ? page.locator(`[data-feature="${step.within}"]`) : page;
    const name = step.isNamePrefix ? new RegExp("^" + step.name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")) : step.name;
    const control = scope.getByRole(step.role, { name, exact: true });
    if (step.within?.startsWith("tour-")) await control.press("Enter");
    else if (width === "phone") await control.tap();
    else await control.click();
  }
}

const routes = new Map();
for (const id of Object.keys(TILES)) routes.set(id, id);
for (const kind of Object.keys(DECISIONS)) {
  if (kind !== "event") routes.set(kind + "-card", kind + "-card");
}
for (const id of Object.values(OWNER_FEATURES)) routes.set(id, id);
for (const id of Object.keys(FEATURES)) {
  if (!["gallery", "tile-swap", "copied", "attachments", "dictation", "goblin-mentions", "shell-mode", "send-now", "slash-menu", "mention-menu"].includes(id)) routes.set(id, id);
}
for (const [variant, kind] of Object.entries(STEPS)) {
  const id = OWNER_FEATURES[kind];
  const card = fixtureFor(FEATURES[id].state).ownerCards.cards[0];
  const shown = card.cause ?? card.need?.kind ?? card.ask?.kind ?? card.state ?? card.tier;
  if (variant !== shown) {
    if (kind === "budget_spent") {
      const { repairs } = TIER_POLICY[variant];
      EXTRA[variant] = () => budgetCard(`budget-${variant}`, {
        tier: variant,
        repairs,
        why: `Its ${variant} checking allows ${repairs} automatic repair${repairs === 1 ? "" : "s"} and all of them are used, yet the last check still failed. Nothing more changes until you look at it.`,
      });
    }
    assert.ok(EXTRA[variant], `No fixture for ${kind} / ${variant}`);
    routes.set(variant, id);
  }
}
for (const variant of Object.keys(EXTRA)) {
  if (variant.startsWith("unreadable-")) routes.set(variant, OWNER_FEATURES.unreadable);
  assert.ok(routes.has(variant), variant);
}
routes.set("offline", "terminal-screen");
routes.set("goblin-empty", "goblin");
routes.set("budget-no-tier", OWNER_FEATURES.budget_spent);
routes.set("budget-paged", OWNER_FEATURES.budget_spent);

async function reviewRoute(browser, surface, id, width, theme) {
  const { mark, state, reach: steps } = FEATURES[id];
  const fixture = fixtureFor(state);
  if (surface === "goblin-empty") fixture.chats.find((chat) => chat.id === "pip-chat").turns = [];
  if (EXTRA[surface]) fixture.ownerCards.cards = [EXTRA[surface]()];
  if (surface === "budget-no-tier") {
    const card = fixture.ownerCards.cards[0];
    delete card.tier;
    card.why = card.why.replace("standard checking", "checking");
  }
  if (surface === "budget-paged") {
    fixture.ownerCards.cards.push(budgetCard("budget-next", { task_id: "export", title: "Export results", created_at_ms: Date.now() }));
  }
  const page = await openPage(browser, fixture, width, theme);
  try {
    const pathSteps = surface === "budget-paged" ? [{ ...steps[width][0], name: "Command Center, 2 waiting" }] : steps[width];
    await reach(page, pathSteps, width);
    const target = page.locator(`[data-feature="${mark}"]`).first();
    await target.waitFor();
    if (id === OWNER_FEATURES.unreadable) {
      const decline = target.getByRole("button", { name: "Decline" });
      assert.equal(await decline.count(), Number(["unreadable-card", "unreadable-key"].includes(surface)), surface);
    }
    if (surface === "offline") {
      await target.getByText("$ cargo check").first().waitFor();
      assert.ok(fixture.sockets.length);
      fixture.isOffline = true;
      fixture.sockets.at(-1).ws.close();
      await page.getByText("Engine offline", { exact: true }).waitFor();
      assert.equal(await page.getByRole("button", { name: "Reconnect" }).count(), 0);
    }
    await page.waitForFunction(() => ![...document.querySelectorAll(".ui [role=status]")].some((line) => /^(Loading|Opening|Checking|Looking)\b/.test(line.textContent.trim())));
    await settle(page, theme);
    await target.scrollIntoViewIfNeeded();
    const route = ["/", ...pathSteps.map((step) => step.name ?? `${step.field} (${step.text})`)].join(" > ");
    const root = page.locator(".ui").first();
    const card = fixture.ownerCards?.cards?.[0];
    if (id === OWNER_FEATURES.budget_spent) {
      await target.getByText(card.title, { exact: true }).waitFor();
      await target.getByText(card.why, { exact: true }).waitFor();
      const repairs = `${card.repairs} ${card.repairs === 1 ? "repair" : "repairs"} used`;
      await target.getByText(card.tier ? `${repairs}, ${card.tier} checking` : repairs, { exact: true }).waitFor();
      assert.equal(await target.locator("[data-pager]").count(), surface === "budget-paged" ? 2 : 0);
    }
    const detail = card?.cause ?? card?.need?.kind ?? card?.ask?.kind ?? card?.state ?? card?.tier;
    const variant = surface !== id ? surface : [state, detail].filter(Boolean).join(" / ");
    await capture(page, root, surface, route, theme, width, variant);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.keyboard.press("Tab");
    await target.evaluate((element) => {
      const controls = "button:enabled, a[href], input:enabled, textarea:enabled";
      for (let scope = element; scope; scope = scope.parentElement) {
        const first = [...scope.querySelectorAll(controls)].find((control) => control.tabIndex >= 0 && control.checkVisibility());
        if (first) {
          first.focus();
          return;
        }
      }
    });
    await root.locator(":focus-visible").first().waitFor({ state: "attached" });
    await settle(page, theme);
    await capture(page, root, surface, route, theme, width, variant + " / keyboard focus / reduced motion");
    if (id === OWNER_FEATURES.budget_spent) {
      await target.getByRole("button", { name: "Open quest", exact: true }).press("Enter");
      await page.locator('[data-feature="quests"] [aria-expanded="true"]').filter({ hasText: card.title }).waitFor();
    }
    if (surface === "goblin-empty") {
      await target.getByRole("button", { name: "Message goblin", exact: true }).press("Enter");
      assert.equal(await page.locator("textarea:focus").getAttribute("aria-label"), "Message Pip");
    }
  } finally {
    await page.close();
  }
}

const GALLERY_SECTIONS = {
  empty: [3, 17],
  frames: [2, 1, 1],
  stream: Array(16).fill(1),
  scenes: Array(8).fill(1),
  cards: [4, 2, 2, 1, 2, 3, 30, 12, 2],
  "merge-train": [7, 4, 3],
  tiles: [1, 1, 1, 1, 1, 1, 2],
  plans: [1, 1, 1, 13],
  quests: [1, 3, 7, 8, 6],
  settings: [2, 2, 15, 5, 3, 4, 5, 9, 6, 4, 7, 1],
  terminal: [7],
  browser: [20],
  connections: [8],
  files: [16],
  git: [6, 15],
};
const EXAMPLES = '[role="group"]:has(> .tile-focus), [aria-label^="Setup: "], [aria-label^="Sign-in: "], [aria-label^="Return report: "], [aria-label^="Landing card: "], [data-frame], .tile-focus';
let galleryInventory;

async function reviewGallery(browser, width, theme) {
  const page = await openPage(browser, fixtureFor(null), width, theme, "#gallery");
  try {
    await page.locator("#git-heading").waitFor();
    await page.emulateMedia({ reducedMotion: "reduce" });
    await settle(page, theme);
    assert.equal(await page.locator(".grid-chat").getByRole("button", { name: /^Command Center/ }).count(), 0, "Chat only reports the waiting count");
    const inventory = [];
    const sections = await page.locator(".ui > section").evaluateAll((sections) => sections.map((section) => section.getAttribute("aria-labelledby").replace(/-heading$/, "")));
    assert.deepEqual(sections.filter((section) => !Object.hasOwn(GALLERY_SECTIONS, section)), ["tokens", "goblins", "controls", "stream-detail", "composer"]);
    for (const [section, counts] of Object.entries(GALLERY_SECTIONS)) {
      const groups = await page.locator(`.ui > section[aria-labelledby="${section}-heading"] > div:has(> h3)`).elementHandles();
      assert.equal(groups.length, counts.length, section);
      for (const [groupIndex, group] of groups.entries()) {
        const { heading, clip, labels } = await group.evaluate((group, selector) => {
          const { x, y, width, height } = group.getBoundingClientRect();
          const labels = [...group.querySelectorAll(selector)].map((element) => {
            if (element.parentElement.closest(selector)) return null;
            return element.getAttribute("aria-label") || element.dataset.feature || element.querySelector("h2,h3")?.textContent || element.querySelector(".font-semibold")?.textContent || "frame";
          });
          return { heading: group.querySelector("h3").textContent, clip: { x: x + scrollX, y: y + scrollY, width, height }, labels };
        }, EXAMPLES);
        const examples = await group.evaluateHandle((group, selector) => [...group.querySelectorAll(selector)], EXAMPLES);
        const elements = await examples.getProperties();
        const samples = labels.flatMap((label, index) => label ? [{ label, target: elements.get(String(index)).asElement() }] : []);
        if (!samples.length) samples.push({ label: heading, target: group });
        assert.equal(samples.length, counts[groupIndex], `${section}: ${heading}`);
        if (section === "scenes" && width === "phone") {
          const fits = await group.evaluate((group) => {
            const pane = group.querySelector(".tile-focus") ?? group.querySelector("textarea, [data-frame]");
            const bounds = pane.getBoundingClientRect();
            const scene = group.getBoundingClientRect();
            return bounds.width > 0 && bounds.left >= scene.left - 1 && bounds.right <= scene.right + 1;
          });
          assert.ok(fits, heading);
        }
        if (section === "plans" && heading === "Stages") {
          const overflow = await group.evaluate((group) => [...group.querySelectorAll("button span")].some((span) => span.textContent.trim() && span.clientWidth > 0 && span.scrollWidth > span.clientWidth + 1));
          assert.equal(overflow, false, "Stage metadata must fit its lane");
        }
        const image = `gallery-${section}-${groupIndex + 1}-${width}-${theme}.png`;
        for (const [index, { label, target }] of samples.entries()) {
          const surface = `${section} / ${heading} / ${index + 1} ${label}`;
          inventory.push(surface);
          assert.ok(await target.isVisible(), surface);
          if (label === "Quests: no quests") assert.ok(await target.$('[data-feature="empty-state"] [data-keycap]'), surface);
          await capture(page, target, surface, "#gallery > " + section, theme, width, label + " / reduced motion", { image, clip });
        }
        await page.screenshot({ path: path.join(OUTPUT, image), fullPage: true, clip });
      }
    }
    galleryInventory ??= inventory;
    assert.deepEqual(inventory, galleryInventory);
    for (const [label, { meter, primary }] of Object.entries(BROWSER_SETUP)) {
      assert.ok(inventory.some((surface) => surface.endsWith(` ${label}`)), label);
      const card = page.getByRole("group", { name: label, exact: true });
      assert.ok(await card.getByRole("img", { name: meter, exact: true }).isVisible(), label);
      assert.deepEqual(await card.locator("[data-keycap]").allInnerTexts(), [primary], label);
    }
    for (const state of ["loading", "error", "stale", "Empty:", "not served"]) assert.ok(inventory.some((item) => item.includes(state)), state);
  } finally {
    await page.close();
  }
}

assert.deepEqual(lintDirectories(process.cwd(), ["src/ui", "src/gallery", "src/shell"]), []);
await mkdir(OUTPUT, { recursive: true });
const browser = await chromium.launch({ executablePath: process.env.GOBLINS_TEST_CHROMIUM });
try {
  const visits = [];
  for (const width of WIDTHS) {
    for (const theme of THEMES) {
      for (const [surface, id] of routes) {
        assert.ok(FEATURES[id] && WIDTHS.some((width) => FEATURES[id].reach[width]), id);
        if (surface in TILES || surface.endsWith("-card") || Object.values(OWNER_FEATURES).includes(id)) assert.ok(FEATURES[id].reach[width], id);
        if (FEATURES[id].reach[width]) visits.push({ surface, id, width, theme });
      }
    }
  }
  async function walk() {
    for (let visit = visits.shift(); visit; visit = visits.shift()) {
      const { surface, id, width, theme } = visit;
      try {
        await reviewRoute(browser, surface, id, width, theme);
      } catch (error) {
        console.error(surface, width, theme, error.message.split("\n")[0]);
        failures.push(`${surface} ${width} ${theme}: ${error.message.split("\n")[0]}`);
      }
    }
  }
  await Promise.all(Array.from({ length: 4 }, walk));
  await Promise.all(WIDTHS.map(async (width) => {
    for (const theme of THEMES) {
      try {
        await reviewGallery(browser, width, theme);
      } catch (error) {
        failures.push(`Gallery ${width} ${theme}: ${error.message.split("\n")[0]}`);
        console.error(width, theme, error);
      }
    }
  }));
} finally {
  await browser.close();
  rows.sort((a, b) => a.surface.localeCompare(b.surface) || a.width - b.width || a.theme.localeCompare(b.theme) || a.state.localeCompare(b.state));
  await writeFile(path.join(OUTPUT, "review.json"), JSON.stringify({ source: "Compiled app with fixture controller and gallery data", references: REFERENCES, tiles: Object.keys(TILES), decisions: Object.keys(DECISIONS), ownerCards: OWNER_FEATURES, rows, failures }, null, 2));
}
assert.deepEqual(failures, []);
console.log(`${routes.size} routes and ${galleryInventory.length} gallery examples, ${rows.length} review rows, ${rows.filter((row) => row.status === "routed").length} routed`);
