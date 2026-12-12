// Fixture controller for the browser contract tests. It serves the built app
// from dist and answers the controller API from explicit fixtures: no live
// provider, engine or Herdr daemon is involved.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { crc32, deflateSync } from "node:zlib";
import packageJson from "../package.json" with { type: "json" };
import { SEEN_VERSION_KEY } from "../src/shell/whats-new-model.ts";

const root = path.resolve(import.meta.dirname, "../dist");
export const origin = "http://127.0.0.1:49000";
export const OWNER_TOKEN = "browser-test-token";
const gib = 1024 ** 3;

const windowsFolder = (...parts) => ({ path: ["/mnt/c", ...parts].join("/"), shown: `C:\\${parts.join("\\")}` });
const entry = (parent, name, changedAt = null) => ({ name, path: `${parent.path}/${name}`, shown: `${parent.shown.replace(/\\$/, "")}\\${name}`, changed_at_ms: changedAt });

export function createFolders() {
  const day = 24 * 60 * 60 * 1000;
  const [top, dev, home] = [windowsFolder(), windowsFolder("dev"), windowsFolder("Users", "dana")];
  const contents = new Map();
  const add = (folder, parent, folders) => contents.set(folder.path, { folder, parent, folders, is_truncated: false });
  add(top, null, [entry(top, "dev"), entry(top, "empty"), entry(top, "Users")]);
  add(dev, top, [entry(dev, "atlas", Date.now() - day), entry(dev, "notes"), entry(dev, "old-site", Date.now() - 200 * day), entry(dev, "shop-api", Date.now() - 2 * day)]);
  add(windowsFolder("empty"), top, []);
  add(home, windowsFolder("Users"), []);
  return {
    places: {
      suggested: dev,
      new_folder: windowsFolder("Users", "dana", "Projects"),
      shortcuts: [
        { name: "Home", ...home },
        { name: "C:", ...top },
      ],
    },
    contents,
  };
}

function answerFolders(fixture, url, method, body) {
  const { places, contents } = fixture.folders;
  if (url.pathname === "/v2/project-folders" && method === "GET") return places;
  if (url.pathname === "/v2/project-folders/contents" && method === "GET") {
    const asked = url.searchParams.get("path").toLowerCase();
    return [...contents.values()].find((held) => held.folder.path.toLowerCase() === asked || held.folder.shown.toLowerCase() === asked);
  }
  if (url.pathname === "/v2/project-folders/default" && method === "POST") {
    const made = places.new_folder;
    places.suggested = made;
    contents.set(made.path, { folder: made, parent: null, folders: [], is_truncated: false });
    return { folder: made };
  }
  assert.equal(url.pathname, "/v2/project-folders/start");
  assert.deepEqual(Object.keys(body).sort(), ["folder", "name"], "a project is started by its folder and name alone");
  const held = contents.get(body.folder);
  const made = entry(held.folder, body.name, Date.now());
  held.folders.push(made);
  return { folder: { path: made.path, shown: made.shown } };
}
const program = (id, name, version, changes = {}) => ({ id, name, found: true, version, detail: null, is_current: null, ...changes });

export function createSetup() {
  return {
    dependencies: [
      program("git", "Git", "2.43.0"),
      program("node", "Node.js", "22.3.0"),
      program("npm", "npm", "10.8.1"),
      program("uv", "uv", "0.5.1"),
      program("bubblewrap", "Bubblewrap", null, { found: false, detail: "bwrap was not found" }),
      program("xvfb", "Xvfb", "21.1.11"),
      program("pasta", "pasta", null, { found: false, detail: "pasta was not found" }),
      program("herdr_core", "Herdr Core", "0.1.23", { detail: "requires 0.1.23", is_current: true }),
      program("browser", "Browser", null, { found: false, detail: "Browser previews are unavailable without a working Bubblewrap sandbox" }),
      program("keyring", "System keyring", "0.12.0", { detail: "found its client program secret-tool; the keyring itself was not opened" }),
    ],
    preparation: [{ id: "install", title: "Install Bubblewrap and pasta", prepares: ["bubblewrap", "pasta"], needs_administrator: true, by_hand: null }],
    outcomes: [],
    partsOutcomes: [],
    gate: null,
    readGate: null,
    reads: 0,
    isRefused: false,
  };
}

function answerSetup(fixture, url, method, body) {
  const setup = fixture.setup;
  if (url.pathname === "/v2/setup" && method === "GET") {
    return { dependencies: setup.dependencies, preparation: setup.preparation, ceo: { assigned: false, project_id: null, chat_id: null }, projects: { registered: fixture.projects.length } };
  }
  if (url.pathname === "/v2/setup/parts") return answerSetupParts(fixture, method, body);
  assert.equal(url.pathname, "/v2/setup/prepare");
  assert.equal(method, "POST");
  assert.deepEqual(body, { step: "install" }, "a press names the install step and nothing else");
  const step = setup.preparation.find((offered) => offered.id === "install");
  assert.ok(step, "only an install the engine offers is pressed");
  const prepared = setup.outcomes.shift() ?? { outcome: "installed" };
  if (prepared.outcome === "installed") {
    for (const dependency of setup.dependencies) if (step.prepares.includes(dependency.id)) Object.assign(dependency, { found: true, version: "9.9.9", detail: null });
    setup.preparation = setup.preparation.filter((offered) => offered !== step);
    if (step.prepares.includes("bubblewrap")) {
      setup.dependencies.find((dependency) => dependency.id === "browser").detail = "Install the pinned browser in Setup";
      setup.preparation.push({ id: "parts", title: "Install the browser", prepares: ["browser"], needs_administrator: false, by_hand: null });
    }
  }
  return { prepared };
}
function answerSetupParts(fixture, method, body) {
  const setup = fixture.setup;
  assert.equal(method, "POST");
  assert.deepEqual(Object.keys(body), ["operation_id"], "a press for Herdr Core and the browser carries its operation alone");
  assert.match(body.operation_id, /^[0-9a-f-]{36}$/);
  const step = setup.preparation.find((offered) => offered.id === "parts");
  assert.ok(step, "only a download the engine offers is pressed");
  const prepared = setup.partsOutcomes.shift() ?? { outcome: "installed" };
  if (prepared.outcome === "installed") {
    setup.preparation = setup.preparation.filter((offered) => offered !== step);
    if (step.prepares.includes("browser")) {
      const browser = setup.dependencies.find((dependency) => dependency.id === "browser");
      Object.assign(browser, { found: true, version: "1.2.3", installed: "1.2.3", is_current: true, detail: "The pinned browser and its sandbox are ready" });
    }
    if (step.prepares.includes("herdr_core")) {
      setup.dependencies.find((dependency) => dependency.id === "herdr_core").installed = "0.1.23";
      const by_hand = "Herdr Core is installed in Goblins's own folder; close Code Goblins and open it again to use it";
      setup.preparation.push({ id: "open_again", title: "Open Code Goblins again", prepares: ["herdr_core"], needs_administrator: false, by_hand });
    }
  }
  return { prepared, dependencies: setup.dependencies, preparation: setup.preparation };
}

const UNSERVED_ROUTES = [
  /^\/v2\/setup(\/|$)/,
  /^\/v2\/updates(\/|$)/,
  /^\/v2\/agents(\/|$)/,
  /^\/v2\/accounts$/,
  /^\/v2\/keys(\/|$)/,
  /^\/v2\/portfolio\/ceo\/(choices|runner)$/,
  /^\/v2\/usage(\/|$)/,
  /^\/v2\/storage(\/|$)/,
  /^\/v2\/environment(\/|$)/,
  /^\/v2\/projects\/[^/]+\/environment(\/|$)/,
  /^\/v2\/chats\/[^/]+\/compact$/,
  /^\/v2\/tasks\/[^/]+\/checks$/,
  /^\/v2\/tasks\/[^/]+\/edits$/,
  /^\/v2\/portfolio\/overlaps\/[^/]+\/decide$/,
  /^\/v2\/merge-train(\/|$)/,
  /^\/v2\/git\//,
  /^\/v2\/projects\/[^/]+\/rules$/,
  /^\/v2\/projects\/[^/]+\/history(\/|$)/,
  /^\/v2\/projects\/[^/]+\/permissions$/,
  /^\/v2\/projects\/[^/]+\/notes$/,
  /^\/v2\/shows(\/|$)/,
  /^\/v2\/portfolio\/proposals\/[^/]+\/revise$/,
  /^\/v2\/browsers(\/|$)/,
  /^\/v2\/phone(\/|$)/,
  /^\/v2\/decision-model(\/|$)/,
  /^\/v2\/cards(\/|$)/,
  /^\/v2\/tasks\/[^/]+\/route$/,
];
const README = "# Atlas\n\nA local project connected to Goblins.\n";
const SAMPLE_PAGE = readFileSync(new URL("../src/gallery/sample-page.jpg", import.meta.url));
const PAGE_SIZE = { width: 800, height: 500 };
const PIXEL_PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+a8ioAAAAASUVORK5CYII=";
const digestOf = (content) => createHash("sha256").update(content).digest("hex");
const JPEG_SIZE_MARKERS = new Set([0xc0, 0xc1, 0xc2]);

function pictureOf(bytes) {
  if (bytes.subarray(1, 4).toString("latin1") === "PNG") return { type: "image/png", width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
  for (let offset = 2; offset < bytes.length; offset += 2 + bytes.readUInt16BE(offset + 2)) {
    if (JPEG_SIZE_MARKERS.has(bytes[offset + 1])) return { type: "image/jpeg", width: bytes.readUInt16BE(offset + 7), height: bytes.readUInt16BE(offset + 5) };
  }
  throw new Error("fixture pictures are PNG or JPEG");
}

export function plainPng(width, height) {
  const chunk = (type, data) => {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([Buffer.from(type, "latin1"), data])));
    return Buffer.concat([length, Buffer.from(type, "latin1"), data, crc]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 0, 0, 0, 0], 8);
  const rows = Buffer.alloc((width + 1) * height, 0x9c);
  for (let row = 0; row < height; row++) rows[row * (width + 1)] = 0;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", header), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

export function serveShows(fixture) {
  fixture.shows = { records: [], pictures: new Map(), quiet: false };
  return fixture.shows;
}

export function addShowPicture(fixture, bytes) {
  const sha256 = digestOf(bytes);
  fixture.shows.pictures.set(sha256, bytes);
  const { width, height } = pictureOf(bytes);
  return { sha256, width, height };
}

export async function openSettingsSection(settings, name) {
  const row = settings.getByRole("button", { name: new RegExp(`^${name}(, update waiting)?$`) });
  const back = settings.getByRole("button", { name: /^Settings\s*Back$/ });
  await row.or(back).filter({ visible: true }).first().waitFor();
  if (!(await row.isVisible())) await back.click();
  await row.click();
}

export const PHONE_ORIGIN = "https://box.example.ts.net";
export const PHONE_PORT = 47100;
export const PAIRING_CODE = "7K3MQ9XD2HRT";
const PAIRING_LIFETIME_MS = 10 * 60_000;
const QR_MODULES = 29;
const QR_QUIET_ZONE = 4;
const DAY_MS = 24 * 60 * 60_000;

function isQrModuleDark(x, y) {
  const finder = [[0, 0], [QR_MODULES - 7, 0], [0, QR_MODULES - 7]].find(([left, top]) => x >= left - 1 && x <= left + 7 && y >= top - 1 && y <= top + 7);
  if (!finder) return (x * 7 + y * 13 + x * y) % 5 < 2;
  const ring = Math.max(Math.abs(x - finder[0] - 3), Math.abs(y - finder[1] - 3));
  return ring !== 2 && ring < 4;
}

export function phoneQrSvg() {
  const span = QR_MODULES + 2 * QR_QUIET_ZONE;
  const modules = [];
  for (let y = 0; y < QR_MODULES; y += 1) {
    for (let x = 0; x < QR_MODULES; x += 1) if (isQrModuleDark(x, y)) modules.push(`M${x + QR_QUIET_ZONE} ${y + QR_QUIET_ZONE}h1v1h-1z`);
  }
  return `<?xml version="1.0" standalone="yes"?><svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="${span}" height="${span}" viewBox="0 0 ${span} ${span}" shape-rendering="crispEdges"><rect width="${span}" height="${span}" fill="#fff"/><path fill="#000" d="${modules.join("")}"/></svg>`;
}

export function phoneDevice(id, label, change = {}) {
  const at = Date.now();
  return { id, label, kind: "owner_phone", created_at_ms: at - DAY_MS, expires_at_ms: at + 29 * DAY_MS, idle_expires_at_ms: at + 7 * DAY_MS, last_seen_at_ms: at - 5 * 60_000, status: "paired", push: true, ...change };
}

export function servePhone(fixture, { origin = PHONE_ORIGIN, running = origin !== null, port = PHONE_PORT, devices = [], isPushEnabled = true } = {}) {
  fixture.phone = { listener: { port, origin, running }, devices, push: { enabled: isPushEnabled }, codes: [PAIRING_CODE], qrSvg: phoneQrSvg(), pairingLifetimeMs: PAIRING_LIFETIME_MS, pairingRefusal: null, revokeRefusal: null, issued: 0 };
  return fixture.phone;
}

function answerPhone(phone, method, parts, body) {
  const path = parts.slice(3).join("/");
  const at = Date.now();
  if (method === "GET" && path === "") {
    const devices = phone.devices.map((device) => (device.status === "pending" && device.expires_at_ms <= at ? { ...device, status: "expired" } : device));
    return { value: { listener: phone.listener, devices, push: phone.push } };
  }
  if (method === "POST" && path === "setup") {
    assert.deepEqual(Object.keys(body).sort(), ["origin", "port"], "setup carries the origin and the port alone");
    if (body.port < 1024) return { status: 400, error: `port ${body.port} is reserved; choose one from 1024 to 65535` };
    phone.listener = { port: body.port, origin: body.origin, running: true };
    return { value: { listener: phone.listener } };
  }
  if (method === "POST" && path === "pairing") {
    assert.deepEqual(Object.keys(body), ["label"], "pairing carries the label alone");
    if (phone.pairingRefusal) return { status: 409, error: phone.pairingRefusal };
    if (!phone.listener.running) return { status: 409, error: "the phone listener is not running" };
    phone.issued += 1;
    const id = `pairing-${phone.issued}`;
    const expiresAt = at + phone.pairingLifetimeMs;
    phone.devices.push({ id, label: body.label, kind: "owner_phone", created_at_ms: at, expires_at_ms: expiresAt, idle_expires_at_ms: null, last_seen_at_ms: null, status: "pending", push: false });
    const code = phone.codes[(phone.issued - 1) % phone.codes.length];
    return { value: { pairing: { id, code, expires_at_ms: expiresAt, address: `${phone.listener.origin}/`, qr_svg: phone.qrSvg } } };
  }
  if (method === "POST" && parts[3] === "devices" && parts[5] === "revoke" && parts.length === 6) {
    assert.deepEqual(body, {}, "a revoke carries an empty body");
    if (phone.revokeRefusal) return { status: 409, error: phone.revokeRefusal };
    const device = phone.devices.find((candidate) => candidate.id === decodeURIComponent(parts[4]));
    if (!device) return { status: 404, error: "no phone has that id" };
    if (device.status === "pending" || device.status === "paired") Object.assign(device, { status: "revoked", push: false });
    return { value: { device } };
  }
  throw new Error(`Unexpected fixture phone API: ${method} /v2/phone/${path}`);
}

export const ARCHIVED_MESSAGE = "Fix the lint warnings in the billing page";
export const ARCHIVED_REPLY = "Fixed all six warnings; the billing tests still pass.";

export function serveArchive() {
  const chat = { kind: "chat", id: "chat-pip-lint", project_id: "atlas", settled_at_ms: Date.UTC(2025, 1, 18, 12), month: "2025-02", bytes: 1_400_000, sha256: "a".repeat(64) };
  const turns = { kind: "turns", id: "ceo--turn-000", project_id: "", settled_at_ms: Date.UTC(2025, 0, 3, 12), month: "2025-01", bytes: 2_600_000, sha256: "b".repeat(64), chat_id: "ceo-chat" };
  const archive = { units: [chat, turns], deletions: [] };
  const page = (kind) => ({ body: { units: archive.units.filter((unit) => unit.kind === kind), next: null } });
  const opened = () =>
    archive.units.includes(chat)
      ? { body: { archived: chat, record: { name: "Pip", spec: { title: "Lint", kind: "claude_code", cwd: "/projects/atlas" } }, chats: [chat.id], turns: [{ id: "turn-1", session_id: "s-1", state: "completed", text: ARCHIVED_MESSAGE, created_at_ms: chat.settled_at_ms, updated_at_ms: chat.settled_at_ms }], replies: [{ turn_id: "turn-1", messages: ["Looking at the billing page.", ARCHIVED_REPLY] }] } }
      : { status: 404, body: { error: `chat ${chat.id} is not archived` } };
  const remove = (request) => {
    const body = request.postDataJSON();
    assert.deepEqual(Object.keys(body).sort(), ["operation_id", "through_month"], "a delete names its operation and month alone");
    archive.deletions.push(body);
    const gone = archive.units.filter((unit) => unit.month <= body.through_month);
    archive.units = archive.units.filter((unit) => !gone.includes(unit));
    return { body: { through_month: body.through_month, months: [...new Set(gone.map((unit) => unit.month))].sort(), units: gone.length } };
  };
  const answers = {
    "/v2/storage/archive/chat": () => page("chat"),
    "/v2/storage/archive/turns": () => page("turns"),
    [`/v2/storage/archive/chat/${chat.id}`]: opened,
    "/v2/storage/archive/delete": remove,
  };
  return { archive, answers };
}

export const BACKUP_STATE_DIR = "/home/dana/.goblins";

export function serveBackup() {
  const unlanded = `${BACKUP_STATE_DIR}/worktrees/atlas/quest-7`;
  const backup = { taken: [], plans: [] };
  const take = (request) => {
    const body = request.postDataJSON();
    assert.deepEqual(Object.keys(body).sort(), ["operation_id", "path"], "a backup names its operation and its path alone");
    backup.taken.push(body);
    return {
      body: {
        operation_id: body.operation_id,
        backup: body.path,
        state_dir: BACKUP_STATE_DIR,
        bytes: 14_000_000,
        files: [{ path: "state.sqlite3", bytes: 14_000_000 }],
        created_at_ms: Date.now(),
        left_out: ["secrets"],
        keys: "Saved keys are not in a backup.",
      },
    };
  };
  const plan = (request) => {
    const isRemovingData = new URL(request.url()).searchParams.get("remove_data") === "true";
    backup.plans.push(isRemovingData);
    const removes = isRemovingData ? [{ path: `${BACKUP_STATE_DIR}/state.sqlite3`, what: "the engine's database; it is in the backup" }] : [];
    const keeps = isRemovingData
      ? [{ path: unlanded, why: "it holds commits that have not landed in its project" }]
      : [{ path: BACKUP_STATE_DIR, why: "all engine data stays; --remove-data removes what the backup holds" }];
    return { body: { state_dir: BACKUP_STATE_DIR, install_dir: null, remove_data: isRemovingData, removes, keeps, notes: ["No branch is removed in any repository."] } };
  };
  return { backup, unlanded, answers: { "/v2/storage/backup": take, "/v2/storage/uninstall-plan": plan } };
}

const galleryJson = (name) => JSON.parse(readFileSync(new URL(`../src/gallery/${name}`, import.meta.url), "utf8"));
export const DECISION_MODEL = galleryJson("decision-model.json").decision_model;
export const DECISION_MODEL_DECISIONS = galleryJson("decision-model-decisions.json").decisions;
export const QUEST_ROUTE = galleryJson("quest-route.json").route;
const SETTINGS_CHANGE_FIELDS = ["confidence_floor", "daily_cap", "enabled", "lane_may_go_down", "model_id", "provider_id", "revision", "uses"];
export const STALE_CARD = "the decision model settings changed since this card was written, so it applies nothing";
export const staleSettings = (revision) => `the decision model settings changed since revision ${revision}; read them again`;

export function modelCard(id, revision, text, changes, atMs = Date.now()) {
  return { id, at_ms: atMs, digest: digestOf(JSON.stringify([revision, changes, text])), text, changes, revision };
}

export function signInCard(agentId, agentName, parts = {}) {
  return { kind: "sign_in", id: `sign-in-${agentId}-default`, agent_id: agentId, agent_name: agentName, account: "default", cause: "not_signed_in", version: "1.0.0", created_at_ms: Date.now() - 120_000, ...parts };
}

export function keyCard(id, need, parts = {}) {
  const receives = need.kind === "provider_key" ? `Every agent signed in with ${need.provider_name} receives it, in every project` : `Every ${need.agent_ids.join(" and ")} conversation in Atlas receives it`;
  return { kind: "key", id, project_id: "atlas", asked_by: { role: "ceo", chat_id: "ceo-chat" }, need, receives, why: "Make the hero image", created_at_ms: Date.now() - 90_000, ...parts };
}

export function budgetCard(id, parts = {}) {
  return { kind: "budget_spent", id, task_id: "fix-parser", project_id: "atlas", title: "Fix the parser", tier: "standard", repairs: 2, why: "Its standard checking allows 2 automatic repairs and all of them are used, yet the last check still failed. Nothing more changes until you look at it.", created_at_ms: Date.now() - 60_000, ...parts };
}

export function elicitationCard(id, ask, parts = {}) {
  return { kind: "elicitation", id, agent_id: "gemini", agent_name: "Gemini CLI", account: "default", message: "Enter the code from your browser", ask, created_at_ms: Date.now() - 45_000, ...parts };
}

export function spendCard(id, parts = {}) {
  return {
    kind: "spend",
    id,
    task_id: "shop-rate-limit",
    quest: "Add rate limiting to the shop API",
    chat_id: "no-such-chat",
    agent_id: "pi-acp",
    agent_name: "Pi",
    provider: "openrouter",
    provider_name: "OpenRouter",
    model: "z-ai/glm-5.4",
    model_name: "GLM 5.4",
    input_price: 1.4,
    output_price: 4.4,
    price_list: { source: "OpenRouter's public model list", dated_ms: Date.UTC(2026, 11, 8), currency: "USD" },
    created_at_ms: Date.now() - 60_000,
    ...parts,
  };
}

export function serveOwnerCards(fixture, cards = []) {
  fixture.ownerCards = { cards, answers: [], savedSecrets: [], approvals: [] };
  return fixture.ownerCards;
}

function answerOwnerCards(model, method, parts, body) {
  if (method === "GET" && parts.length === 3) return { value: { cards: model.cards, spend_approvals: model.approvals } };
  if (method === "POST" && parts[4] === "withdraw") {
    assert.deepEqual(body, {});
    const approval = model.approvals.findIndex((card) => card.id === parts[3]);
    if (approval < 0) return { status: 409, error: "This approval is no longer active" };
    model.approvals.splice(approval, 1);
    return { value: { withdrawn: true } };
  }
  const index = model.cards.findIndex((card) => card.id === decodeURIComponent(parts[3] ?? ""));
  const action = parts[4];
  if (method !== "POST" || parts.length !== 5 || !["decline", "answer", "allow"].includes(action)) return { status: 404, error: "no such card route" };
  if (index < 0) return { status: 404, error: "card does not exist" };
  const card = model.cards[index];
  if (action === "allow") {
    assert.deepEqual(body, {});
    model.cards.splice(index, 1);
    return { value: { allowed: true } };
  }
  if (action === "decline") {
    assert.deepEqual(body, {});
    model.cards.splice(index, 1);
    return { value: { declined: true } };
  }
  model.answers.push({ id: card.id, ...body });
  model.cards.splice(index, 1);
  return { value: { answered: true } };
}

export function serveDecisionModel(fixture, { settings = structuredClone(DECISION_MODEL), decisions = structuredClone(DECISION_MODEL_DECISIONS), cards = [], routes = new Map() } = {}) {
  fixture.decisionModel = { settings, decisions, cards, routes };
  return fixture.decisionModel;
}

function isOverCeiling(choice, ceiling, currency) {
  if (ceiling === null) return false;
  if (choice.input_price === undefined || currency !== ceiling.currency) return true;
  return Math.max(choice.input_price, choice.output_price) > ceiling.per_million;
}

const ownChoiceOf = (settings) => (settings.model?.is_owner_choice ? settings.model.id : null);

function settleModel(settings, { ownChoice, ...change }) {
  const at = Date.now();
  Object.assign(settings, change, { revision: settings.revision + 1 });
  settings.choices = settings.choices.map((choice) => ({ ...choice, is_owner_choice: choice.id === ownChoice, is_over_ceiling: isOverCeiling(choice, settings.ceiling, settings.price_list?.currency) }));
  settings.model = settings.choices.find((choice) => choice.is_owner_choice) ?? settings.choices.find((choice) => !choice.is_over_ceiling) ?? null;
  settings.projects = settings.projects.map((project) => (project.may_send && project.granted_at_ms === undefined ? { ...project, granted_by: "owner", granted_at_ms: at } : project));
  const sends = settings.projects.some((project) => project.may_send);
  settings.state = !settings.enabled ? "off" : settings.model === null ? "needs_model" : !settings.provider?.key_is_set ? "needs_key" : !sends ? "needs_projects" : settings.window.calls >= settings.daily_cap ? "over_cap" : "on";
}

function grantOnly(settings, projectIds) {
  return settings.projects.map(({ id, name, may_send, granted_by, granted_at_ms }) =>
    projectIds.includes(id) ? (may_send ? { id, name, may_send, granted_by, granted_at_ms } : { id, name, may_send: true }) : { id, name, may_send: false },
  );
}

function answerDecisionModel(model, method, parts, body, url) {
  const { settings } = model;
  const path = parts.slice(3).join("/");
  const reply = () => ({ value: { decision_model: settings } });
  if (parts[2] === "tasks") {
    const route = model.routes.get(decodeURIComponent(parts[3]));
    return route ? { value: { route } } : { status: 404, error: "this task has no recorded route" };
  }
  if (method === "GET" && path === "") return reply();
  if (method === "GET" && path === "decisions") return { value: { decisions: model.decisions.slice(0, Number(url.searchParams.get("limit"))) } };
  if (method === "GET" && path === "cards") return { value: { cards: model.cards.map(({ revision: _revision, ...card }) => card) } };
  if (method === "POST" && path === "") {
    assert.deepEqual(Object.keys(body).sort(), SETTINGS_CHANGE_FIELDS, "a change carries the whole of the settings");
    if (body.revision !== settings.revision) return { status: 400, error: staleSettings(body.revision) };
    if (body.model_id !== null) assert.equal(body.provider_id, settings.provider.id, "a model is chosen with its provider");
    if (body.model_id !== null && !settings.choices.some((choice) => choice.id === body.model_id)) return { status: 400, error: `${settings.provider.id} lists no model ${body.model_id}` };
    const { revision: _revision, provider_id: _provider, model_id: ownChoice, ...change } = body;
    settleModel(settings, { ...change, ownChoice });
    return reply();
  }
  if (method === "POST" && path === "projects") {
    assert.deepEqual(Object.keys(body).sort(), ["project_ids", "revision"], "a grant carries the revision and the whole list of projects");
    if (body.revision !== settings.revision) return { status: 400, error: staleSettings(body.revision) };
    const unknown = body.project_ids.find((projectId) => !settings.projects.some((project) => project.id === projectId));
    if (unknown !== undefined) return { status: 400, error: `${unknown} is not a registered project` };
    settleModel(settings, { projects: grantOnly(settings, body.project_ids), ownChoice: ownChoiceOf(settings) });
    return reply();
  }
  if (method === "POST" && path === "ceiling") {
    assert.deepEqual(Object.keys(body).sort(), ["ceiling", "revision"], "a ceiling carries the ceiling and the revision it was set at");
    if (body.revision !== settings.revision) return { status: 400, error: staleSettings(body.revision) };
    settleModel(settings, { ceiling: body.ceiling, ownChoice: ownChoiceOf(settings) });
    return reply();
  }
  if (method === "POST" && parts[3] === "cards" && parts.length === 6 && ["apply", "decline"].includes(parts[5])) {
    assert.deepEqual(Object.keys(body), ["digest"], "a press on a card carries its digest alone");
    const card = model.cards.find((candidate) => candidate.id === decodeURIComponent(parts[4]));
    if (!card) return { status: 400, error: "no such decision model card" };
    if (card.digest !== body.digest) return { status: 400, error: "the card pressed is not the card shown" };
    model.cards = model.cards.filter((candidate) => candidate !== card);
    if (parts[5] === "decline") return reply();
    if (card.revision !== settings.revision) return { status: 400, error: STALE_CARD };
    const { model_id: modelId, daily_cap: cap, project_ids: projectIds } = card.changes;
    settleModel(settings, {
      ...(cap === undefined ? {} : { daily_cap: cap }),
      projects: grantOnly(settings, projectIds),
      ownChoice: modelId ?? ownChoiceOf(settings),
    });
    return reply();
  }
  throw new Error(`Unexpected fixture decision model API: ${method} ${url.pathname}`);
}

export const SAMPLE_SITE_PICTURE = readFileSync(new URL("../src/gallery/sample-site.jpg", import.meta.url));
const LOOPBACK_HOSTS = new Set(["localhost", "127.0.0.1", "[::1]"]);
const WEB_PROTOCOLS = new Set(["http:", "https:"]);
const NOBODY_DRIVES = { who: "nobody", chat_id: null, tool: null, refused: 0 };
const PAGE_TITLES = new Map([
  ["http://localhost:3000/", "Maple Lane Bakery"],
  ["http://localhost:3000/login", "Sign in"],
  ["http://localhost:3000/signup", "Sign up"],
  ["http://localhost:3000/dashboard", "Dashboard"],
  ["http://127.0.0.1:5173/", "Vite app"],
]);

export function serveSites(fixture) {
  fixture.sites = { list: { scanned_at_ms: 0, truncated: false, sites: [] }, pictures: new Map() };
  return fixture.sites;
}

export function addSitePicture(fixture, bytes) {
  const sha256 = digestOf(bytes);
  fixture.sites.pictures.set(sha256, bytes);
  const { width, height } = pictureOf(bytes);
  return { sha256, width, height };
}

export function fixtureTab({ id, owner, chat_id = null, title, addresses, at = addresses.length - 1, driver = NOBODY_DRIVES }) {
  return { id, owner, chat_id, title, history: [...addresses], at, driver };
}

function titleOf(address) {
  return PAGE_TITLES.get(address) ?? (URL.canParse(address) ? new URL(address).host : "");
}

function addressRefusal(address) {
  if (!URL.canParse(address)) return "Only http and https addresses open";
  const url = new URL(address);
  if (url.protocol === "file:") return "Files do not open here";
  if (!WEB_PROTOCOLS.has(url.protocol)) return "Only http and https addresses open";
  return url.origin === origin ? "The engine's own address does not open here" : null;
}

const AWAY_SPENT = "Goblins has no figure for what this stretch spent. Goblins never estimates one.";
const AWAY_REFUSED_WHILE_SAVING = "Away is turning off and its return report is being saved; try again once it reads off";
const awayUnreadable = (reason) => `Away's switch cannot be read (${reason}); nothing is decided or landed until the owner resets it by turning Away off through his own app or terminal`;

export const TRAIN_REMOVAL_REFUSED_WHILE_AWAY = "Removing a merge train entry is the owner's alone, and while Away is on or its switch cannot be read Goblins does not do it; the owner turns Away off first";
export const PLAIN_TRAIN_REMOVAL = "the owner removed it from the merge train";
export const POSSIBLE_MERGE_REMOVAL = "the owner removed it while a push or a merge of its pull request may have happened; inspect the pull request before landing the task again";
const REMOVABLE_LANDINGS = new Set(["queued", "verifying", "requested", "uncertain", "awaiting_owner"]);

const LISTED_ONLY = ["pull_request_url", "checks"];

function storedLanding(projectId, entry, hasPossibleMerge) {
  return {
    ...Object.fromEntries(Object.entries(entry).filter(([key]) => !LISTED_ONLY.includes(key))),
    project_id: projectId,
    worktree_project_id: `task-${entry.task_id}`,
    branch: `goblins/${entry.task_id}`,
    fingerprint: "f".repeat(64),
    gate: { id: "", argv: ["cargo", "test"], resources: { memory_bytes: 2 * gib, cpu_slots: 1, disk_bytes: 256 * 1024 ** 2, max_processes: 512, enforcement: "admission_only" }, priority: 0, environment_digest: "local-default-v1" },
    body: `Goblins task ${entry.task_id}, verified and reviewed.\n\n${entry.title}\n`,
    evidence: null,
    gate_id: null,
    away_decision: null,
    has_possible_merge: hasPossibleMerge,
  };
}

export function awayStretch(id, sinceMs = Date.now()) {
  return { id, since_ms: sinceMs, turned_on_by: { by: "owner_api" } };
}

function awayDecision(seq, question, decided, options, evidence, subject, taskId) {
  return {
    seq,
    stretch_id: "away-sample",
    request_id: `decision-${seq}`,
    recorded_at_ms: Date.now(),
    record: { outcome: "decided", question, options, decided, evidence, subject, task_id: taskId },
    change: `/v2/away/decisions/${seq}/change`,
  };
}

export function sampleAwayReport() {
  const at = Date.now();
  return {
    finished: [
      { task_id: "login-quest", title: "Login tests", project_id: "atlas", state: "ready", merge: "merged", goblin: "Pip" },
      { task_id: "export-quest", title: "Export speed", project_id: "atlas", state: "ready", merge: "head_changed", goblin: null },
    ],
    decided_for_owner: [awayDecision(4, "Which schema?", "v2", ["v1", "v2"], "v2 keeps the old readers working.", { kind: "choice" }, null)],
    decided_for_goblins: [
      awayDecision(5, "Retry the flaky checkout test?", "retry twice", ["retry twice", "quarantine"], "It failed 1 run in 12.", { kind: "goblin_question", project_id: "atlas", question_id: "retry" }, "login-quest"),
    ],
    done_through_owner_api: [
      { at_ms: at, kind: "delivery", operation: "merge", project_id: "atlas", operation_id: "merge-1" },
      { at_ms: at, kind: "answered_permission", chat_id: "pip-chat", turn_id: "pip-turn", request_id: "run-tests", option_index: 0 },
      { at_ms: at, kind: "decided_connector_call", project_id: "atlas", server_id: "github", operation_id: "search-1", approved: true },
      { at_ms: at, kind: "message_to_ceo", chat_id: "ceo-chat", turn_id: "owner-6", text: "Ship it once the checks pass." },
      { at_ms: at, kind: "rotated_key", provider: "lantern" },
    ],
    needs_owner: [
      { kind: "step", seq: 6, what: "Sign in to the registry", why: "sign_in", card: { project_id: "atlas", question_id: "away-6" } },
      { kind: "landing", task_id: "export-quest", title: "Export speed", project_id: "atlas" },
    ],
    under_way: [{ task_id: "docs-update", title: "Docs update", project_id: "studio", state: "implementing", merge: null, goblin: "Wren" }],
  };
}

export function longAwayReport(count) {
  const at = Date.now();
  return {
    ...sampleAwayReport(),
    decided_for_owner: Array.from({ length: count }, (_, index) =>
      awayDecision(1000 + index, `Which retry limit for batch ${index + 1}?`, "two", ["one", "two"], "Two retries cover the slow runs.", { kind: "choice" }, null),
    ),
    decided_for_goblins: [],
    done_through_owner_api: Array.from({ length: count }, (_, index) => ({ at_ms: at, kind: "answered_question", project_id: "atlas", question_id: `batch-${index}` })),
    notes: [
      `this stretch reached the ${count} decisions and steps one stretch keeps, so the CEO's later ones were refused and are not here`,
      `12 more of what was done through the owner's API in this stretch is not listed, past the first ${count}`,
    ],
  };
}

function createAway() {
  const away = {
    switch: { state: "off" },
    staleSwitch: null,
    openStretch: null,
    lastReport: null,
    reports: new Map(),
    changes: new Map(),
    nextReport: {},
    awayForMs: null,
    stretches: 0,
    save(stretch, isReset) {
      const endedAt = away.awayForMs === null ? Date.now() : stretch.since_ms + away.awayForMs;
      const report = {
        stretch,
        ending: { ended_at_ms: endedAt, turned_off_by: { by: "owner_api" } },
        is_reset: isReset,
        finished: [],
        decided_for_owner: [],
        decided_for_goblins: [],
        done_through_owner_api: [],
        spent: AWAY_SPENT,
        needs_owner: [],
        under_way: [],
        notes: [],
        saved_at_ms: endedAt,
        ...away.nextReport,
      };
      away.reports.set(stretch.id, report);
      away.lastReport = stretch.id;
    },
    turnOn() {
      const current = away.switch;
      if (current.state === "turning_off") return AWAY_REFUSED_WHILE_SAVING;
      if (current.state === "unreadable") return awayUnreadable(current.reason);
      if (current.state === "off") {
        away.stretches += 1;
        away.openStretch = awayStretch(`away-${away.stretches}`);
        away.switch = { state: "on", stretch: away.openStretch };
      }
      return null;
    },
    turnOff() {
      const current = away.switch;
      if (current.state === "on" || current.state === "turning_off") away.save(current.stretch, false);
      else if (current.state === "unreadable" && away.openStretch) away.save(away.openStretch, true);
      away.switch = { state: "off" };
      away.openStretch = null;
    },
    decision(seq) {
      return [...away.reports.values()].flatMap((report) => [...report.decided_for_owner, ...report.decided_for_goblins]).find((decided) => decided.seq === seq);
    },
  };
  return away;
}

export function isUnservedRoute(address) {
  if (!URL.canParse(address)) return false;
  const { pathname } = new URL(address);
  return UNSERVED_ROUTES.some((pattern) => pattern.test(pathname));
}

function answerConnectorOAuth(fixture, method, parts, body) {
  const server = fixture.catalog.document.mcp_servers.find((item) => item.id === decodeURIComponent(parts[4]));
  assert.ok(server, "OAuth requests name a catalog connector");
  const endpoint = server.transport.kind === "http" ? new URL(server.transport.url) : null;
  const canSignIn = server.enabled && !server.auth_profile_id && !server.environment_id &&
    endpoint?.protocol === "https:" && !endpoint.search && !endpoint.hash;
  const roots = server.project_roots ?? [];
  const inScope = (project) => !roots.length || roots.some((root) => project.cwd === root || project.cwd.startsWith(`${root}/`));
  const grant = (projectId) => `${server.id}:${projectId}`;
  if (method === "GET" && parts.length === 6) {
    const accounts = [];
    for (const project of fixture.projects) {
      const isSignedIn = fixture.oauthGrants.has(grant(project.id));
      if (isSignedIn || (canSignIn && inScope(project))) {
        accounts.push({ project_id: project.id, signed_in: isSignedIn, needs_encrypted_store_approval: false });
      }
    }
    return { accounts };
  }
  assert.equal(method, "POST");
  assert.equal(parts.length, 7);
  if (parts[6] === "sign-out") {
    assert.ok(fixture.oauthGrants.delete(grant(body.project_id)), "sign-out names a saved project grant");
    return { signed_in: false };
  }
  assert.equal(parts[6], "start");
  assert.ok(canSignIn && fixture.projects.some((project) => project.id === body.project_id && inScope(project)));
  const resource_origin = endpoint.origin;
  const issuer_origin = fixture.oauthIssuers.get(server.id) ?? resource_origin;
  const origins = { resource_origin, issuer_origin };
  if (body.confirm) assert.deepEqual(body.confirm, origins);
  return { ...origins, link: resource_origin === issuer_origin || body.confirm ? `${issuer_origin}/authorize` : null };
}

export function createFixtureController() {
  const requests = [],
    reads = [],
    frames = [];
  const projects = [
    { id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 },
    { id: "studio", name: "Studio", cwd: "/projects/studio", created_at_ms: 0 },
  ];
  const sessions = ["api-cleanup", "tests-watch"].map((id) => ({
    id,
    cwd: projects[0].cwd,
    core_id: "fixture-core",
    address: `terminal-${id}`,
    launch_state: "running",
    resources: {
      memory_bytes: 2 * gib,
      cpu_slots: 1,
      disk_bytes: 256 * 1024 ** 2,
      max_processes: 512,
      enforcement: "admission_only",
    },
    priority: 0,
    queue_reasons: [],
    terminal: {},
    verification: "not_run",
    reservation_held: true,
    last_error: null,
    unresolved_operations: [],
    created_at_ms: 0,
    updated_at_ms: 0,
  }));
  sessions.push({
    ...sessions[0],
    id: "docs-update",
    launch_state: "queued",
    core_id: null,
    address: null,
    reservation_held: false,
    queue_reasons: [
      {
        code: "memory_budget",
        message: "Waiting for 2 GiB of available capacity.",
      },
    ],
  });
  sessions.push({
    ...sessions[0],
    id: "format-check",
    launch_state: "finished",
    reservation_held: false,
    terminal: { exit_code: 0 },
  });
  const resources = {
    snapshot: {
      measured_at_ms: Date.now(),
      total_memory_bytes: 16 * gib,
      available_memory_bytes: 10 * gib,
      logical_cpus: 8,
      cpu_usage_percent: 12,
      disk_available_bytes: 120 * gib,
      disk_path: "/state",
      measurement_scope: "linux_container",
      notes: [],
    },
    policy: { max_concurrent_jobs: 4 },
    budget: {
      host_memory_reserve_bytes: 4 * gib,
      memory_budget_bytes: 12 * gib,
      memory_reserved_bytes: 4 * gib,
      memory_available_for_jobs_bytes: 8 * gib,
      cpu_slot_budget: 8,
      cpu_slots_reserved: 2,
      disk_reserved_bytes: 512 * 1024 ** 2,
    },
    active_jobs: 2,
    queued_jobs: 1,
    enforcement: {
      available: false,
      backend: null,
      reason: "No delegated hard-limit boundary is available.",
    },
  };
  const workflows = [
    {
      id: "release-plan",
      title: "Release review",
      state: "waiting_approval",
      verification: "not_run",
      nodes: [
        {
          id: "independent-review",
          depends_on: [],
          session_id: null,
          state: "awaiting_approval",
          exit_code: null,
          last_error: null,
          approval_message: "Continue with the reviewed changes?",
        },
      ],
    },
  ];
  const catalog = {
    schema_version: 1,
    revision: 0,
    document: {
      harnesses: [
        {
          id: "claude-code",
          label: "Claude Code",
          vendor: "claude_code",
          enabled: true,
          executable: "claude",
          arguments: [],
          protocol: "json_lines",
          capabilities: ["coding", "structured_chat", "streaming", "resume"],
          rank: 0,
          project_roots: [],
          mcp_server_ids: [],
          environment_id: "local",
          auth_profile_id: "claude-login",
        },
        {
          id: "codex",
          label: "Codex",
          vendor: "codex",
          enabled: true,
          executable: "codex",
          arguments: [],
          protocol: "json_lines",
          capabilities: ["coding", "structured_chat", "streaming", "resume"],
          rank: 0,
          project_roots: [],
          mcp_server_ids: [],
        },
        {
          id: "acp-fixture",
          label: "Fixture ACP",
          vendor: "custom",
          enabled: false,
          executable: "/fixture/adapter",
          arguments: [],
          protocol: "acp",
          capabilities: ["structured_chat", "streaming"],
          rank: 0,
          project_roots: [],
          mcp_server_ids: [],
        },
      ],
      auth_profiles: [
        {
          id: "claude-login",
          label: "Claude login",
          enabled: true,
          kind: "external_login",
          readiness: "declared_ready",
          project_roots: [],
        },
      ],
      environments: [
        {
          id: "local",
          label: "Local",
          enabled: true,
          backend: "local_herdr",
          mode: "inherit_core",
          inherit: [],
          unset: [],
          set: {},
          project_roots: [],
        },
      ],
      mcp_servers: [
        {
          id: "browser-tools",
          label: "Browser tools",
          enabled: true,
          transport: {
            kind: "stdio",
            executable: "playwright-mcp",
            arguments: [],
          },
          allowed_tools: [
            "browser_snapshot",
            "browser_navigate",
            "browser_take_screenshot",
          ],
          approval_required: true,
          project_roots: [],
        },
      ],
      browsers: [
        {
          id: "local-preview",
          label: "Atlas preview",
          enabled: true,
          kind: "preview",
          url: "http://localhost:3000",
          project_roots: [],
        },
        {
          id: "controlled",
          label: "Controlled browser",
          enabled: true,
          kind: "controlled",
          control_protocol: "mcp",
          mcp_server_id: "browser-tools",
          url: "https://example.org",
          project_roots: [],
        },
      ],
    },
    runtime: {
      harness_drivers: [
        {
          vendor: "claude_code",
          protocol: "json_lines",
          capabilities: ["structured_chat", "streaming", "resume"],
        },
      ],
      mcp_transports: ["stdio"],
      browser_controls: ["mcp"],
    },
  };
  const tasks = [];
  const operations = [];
  const deliveryRecords = { commit: [], ship: [], merge: [] };
  const chats = [],
    context = [
      {
        id: "conventions",
        title: "Project conventions",
        body: "Use Rust for the controller. Keep view state separate from job state.",
        updated_at_ms: 1,
      },
    ],
    gates = [],
    approvals = [];
  const a2uiPreview = [
    { version: "v0.9.1", createSurface: { surfaceId: "fixture", catalogId: "https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json" } },
    { version: "v0.9.1", updateComponents: { surfaceId: "fixture", components: [{ id: "root", component: "Text", text: { path: "/summary" } }] } },
    { version: "v0.9.1", updateDataModel: { surfaceId: "fixture", path: "/summary", value: "A2UI verification details" } },
    { version: "v0.9.1", createSurface: { surfaceId: "quest-fixture", catalogId: "https://codegoblins.local/a2ui/quest/v0_9_1" } },
    { version: "v0.9.1", updateComponents: { surfaceId: "quest-fixture", components: [{id:"root",component:"QuestPanel",title:"Workshop quest",child:"body"},{id:"body",component:"Text",text:"Review the reported test evidence."}] } },
  ].map(value => JSON.stringify(value)).join("\n");
  const question = { id: "release-order", project_id: "atlas", prompt: "Which task should run first?\n\n```goblin-ui\n"+JSON.stringify({version:1,kind:"bar",title:"Decision evidence",unit:"minutes",items:[{label:"Checks",value:2},{label:"Review",value:5}]})+"\n```", choices: ["Run checks", "Review changes"], recommended: 0, answer: null, created_at_ms: Date.now() };
  const acpPermission = {
    id: "11111111-1111-4111-8111-111111111111",
    chat_id: "fixture-acp",
    turn_id: "fixture-turn",
    title: "Run scoped tests",
    tool_kind: "execute",
    options: [{index: 0, kind: "allow_once", label: "Run tests"}, {index: 1, kind: "reject_once", label: "Deny"}],
    created_at_ms: Date.now(),
    expires_at_ms: Date.now() + 300000,
  };
  const sshProfiles = new Map();
  const observedSessions = new Set();
  const fixture = {
    requests,
    reads,
    frames,
    sockets: [],
    isOffline: false,
    projects,
    sessions,
    catalog,
    oauthGrants: new Set(),
    oauthIssuers: new Map(),
    tasks,
    operations,
    chats,
    context,
    question,
    approvals,
    ceoFixture: null,
    ceoStartError: null,
    projectRegisterError: null,
    sessionStartRefusal: null,
    isServingAttachments: true,
    attachmentRefusal: null,
    chatsTakingNoPictures: new Set(),
    attachmentUploads: [],
    queueRefusal: null,
    failedOnPurpose: new Set(),
    head: "abc123def456",
    // ACP permission requests still waiting, and the last decision posted for one.
    permissions: [acpPermission],
    permissionChoice: undefined,
    // The state a turn starts in. The default is a turn that has already finished.
    nextTurnState: "completed",
    // Journal rows by turn ID. A turn with no entry replays the stock journal,
    // unless isScriptingTurns says every journal comes from this map.
    turnEvents: new Map(),
    isScriptingTurns: false,
    observations: [],
    proposals: [],
    proposalSpecs: new Map(),
    isServingRevisions: false,
    plans: [],
    wake: { pending_id: null, is_enqueued: false, last_error: null },
    registry: [],
    playbooks: [],
    updates: null,
    uiState: new Map(),
    uiVersions: new Map(),
    keptEntries: (prefix) =>
      [...fixture.uiState]
        .filter(([key]) => key.startsWith(prefix))
        .map(([, value]) => JSON.parse(value))
        .sort((one, other) => one.at - other.at)
        .flatMap((chat) => chat.entries),
    isRefusingUiState: false,
    agents: null,
    setup: null,
    folders: createFolders(),
    gates,
    questChecks: new Map(),
    rules: new Map(),
    edits: new Map(),
    overlapRefusals: new Map(),
    trains: null,
    gitHosting: null,
    possibleMerges: new Set(),
    isServingFiles: true,
    away: createAway(),
    projectFiles: new Map(),
    fileContents: new Map(),
    fileRefusals: new Map(),
    pictures: new Map(),
    changes: new Map(),
    history: new Map(),
    commitDiffs: new Map(),
    editing: new Map(),
    notes: new Map(),
    shows: null,
    speech: { isReady: false, heard: "Check the test suite" },
    speechUploads: [],
    browsers: null,
    sites: null,
    tabsOpened: 0,
    browserSockets: [],
    browserMessages: [],
    phone: null,
    whatsNewSeen: packageJson.version,
    decisionModel: null,
    ownerCards: null,
    launchCodes: new Set(),
    launchAddress,
    sendBrowserFrame,
    grantBrowser,
    install,
  };
  function launchAddress(address) {
    const url = new URL(address);
    const code = randomBytes(32).toString("hex");
    fixture.launchCodes.add(code);
    url.hash = [url.hash.slice(1), `launch=${code}`].filter(Boolean).join("&");
    return url.href;
  }
  function sendBrowserFrame(socket, frame = SAMPLE_PAGE) {
    if (socket.isAwaitingAck) return false;
    socket.isAwaitingAck = true;
    socket.framesSent += 1;
    socket.ws.send(frame);
    return true;
  }
  function shownTabOf(socket) {
    return socket.browser.tabs.find((tab) => tab.id === socket.shown) ?? null;
  }
  function sendBrowser(socket, message) {
    socket.ws.send(JSON.stringify(message));
  }
  function sendTabs(socket) {
    const tabs = socket.browser.tabs.map((tab) => ({ id: tab.id, owner: tab.owner, chat_id: tab.chat_id, title: tab.title, address: tab.history[tab.at] }));
    sendBrowser(socket, { type: "tabs", tabs, shown: socket.shown });
  }
  function sendPage(socket) {
    const tab = shownTabOf(socket);
    if (!tab) return;
    const address = tab.history[tab.at];
    const url = URL.canParse(address) ? new URL(address) : null;
    const isLoopback = url !== null && WEB_PROTOCOLS.has(url.protocol) && LOOPBACK_HOSTS.has(url.hostname);
    const isSite = isLoopback && socket.browser.siteOrigins.includes(url.origin);
    const page = { type: "page", tab: tab.id, address, can_back: tab.at > 0, can_forward: tab.at < tab.history.length - 1, local: isLoopback ? isSite : null, started_by_chat_id: isSite ? socket.browser.startedBy : null };
    sendBrowser(socket, page);
    sendBrowserFrame(socket);
  }
  function sendDriver(socket, tab, driver = tab.driver) {
    sendBrowser(socket, { type: "driver", tab: tab.id, ...driver });
  }
  function grantBrowser(socket, change = {}) {
    const tab = shownTabOf(socket);
    socket.ownerTab = tab.id;
    sendDriver(socket, tab, { who: "owner", chat_id: tab.chat_id, tool: null, refused: 0, ...change });
  }
  function showBrowserTab(socket, tabId) {
    socket.shown = tabId;
    sendTabs(socket);
    const tab = shownTabOf(socket);
    if (!tab) return;
    sendDriver(socket, tab);
    sendPage(socket);
  }
  function navigateBrowser(socket, address) {
    const refusal = addressRefusal(address);
    if (refusal) {
      sendBrowser(socket, { type: "refused", address, reason: refusal });
      return;
    }
    const tab = shownTabOf(socket);
    tab.history = [...tab.history.slice(0, tab.at + 1), address];
    tab.at = tab.history.length - 1;
    tab.title = titleOf(address);
    sendTabs(socket);
    sendPage(socket);
  }
  function openBrowserTab(socket, address) {
    const refusal = address === undefined ? null : addressRefusal(address);
    if (refusal) {
      sendBrowser(socket, { type: "refused", address, reason: refusal });
      return;
    }
    fixture.tabsOpened += 1;
    const opened = fixtureTab({ id: `opened-${fixture.tabsOpened}`, owner: "you", title: titleOf(address ?? ""), addresses: [address ?? "about:blank"] });
    socket.browser.tabs.push(opened);
    showBrowserTab(socket, opened.id);
  }
  function closeBrowserTab(socket, tabId) {
    socket.browser.tabs = socket.browser.tabs.filter((tab) => tab.id !== tabId);
    if (socket.shown === tabId) showBrowserTab(socket, socket.browser.tabs.at(-1)?.id ?? null);
    else sendTabs(socket);
  }
  function goBrowser(socket, to) {
    const tab = shownTabOf(socket);
    if (to === "back") tab.at = Math.max(0, tab.at - 1);
    if (to === "forward") tab.at = Math.min(tab.history.length - 1, tab.at + 1);
    sendTabs(socket);
    sendPage(socket);
  }
  function receiveBrowserMessage(socket, message) {
    if (message.type === "ack") socket.isAwaitingAck = false;
    if (message.type === "take" && socket.browser.grantsControl) grantBrowser(socket);
    if (message.type === "release") {
      socket.ownerTab = null;
      const tab = shownTabOf(socket);
      if (tab) sendDriver(socket, tab, NOBODY_DRIVES);
    }
    if (message.type === "open") navigateBrowser(socket, message.address);
    if (message.type === "go") goBrowser(socket, message.to);
    if (message.type === "tab" && message.action === "show") showBrowserTab(socket, message.tab);
    if (message.type === "tab" && message.action === "new") openBrowserTab(socket, message.address);
    if (message.type === "tab" && message.action === "close") closeBrowserTab(socket, message.tab);
  }
  async function install(page) {
    if (fixture.whatsNewSeen !== null) {
      await page.addInitScript(
        ([key, version, served]) => {
          if (location.origin === served && localStorage.getItem(key) === null) localStorage.setItem(key, version);
        },
        [SEEN_VERSION_KEY, fixture.whatsNewSeen, origin],
      );
    }
    const goto = page.goto.bind(page);
    page.goto = async (address, options) => {
      if (new URL(address).origin !== origin) return goto(address, options);
      if (new URL(page.url()).origin === origin) await goto("about:blank");
      return goto(launchAddress(address), options);
    };
    await page.routeWebSocket(
      /ws:\/\/127\.0\.0\.1:49000\/v2\/sessions\/[^/]+\/terminal\/ws/,
      (ws) => {
        const id = new URL(ws.url()).pathname.split("/")[3];
        frames.push({ type: "attached", url: ws.url() });
        fixture.sockets.push({ id, ws });
        ws.onMessage((data) => {
          const frame = JSON.parse(String(data));
          frames.push({ id, ...frame });
        });
        ws.send(JSON.stringify({ type: "ready", cols: 80, rows: 24, observe: observedSessions.has(id) }));
        ws.send(
          Buffer.from(
            `\x1b[32m${id}\x1b[0m ~/projects/atlas\r\n$ cargo check\r\n    Checking atlas v0.1.0\r\n    Finished dev profile in 0.42s\r\n$ `,
          ),
        );
      },
    );
    await page.routeWebSocket(/ws:\/\/127\.0\.0\.1:49000\/v2\/browsers\/[^/]+\/ws/, (ws) => {
      const id = decodeURIComponent(new URL(ws.url()).pathname.split("/")[3]);
      const browser = fixture.browsers.get(id);
      const socket = { id, ws, browser, url: ws.url(), shown: browser.shown, ownerTab: null, isAwaitingAck: false, isClosed: false, framesSent: 0 };
      fixture.browserSockets.push(socket);
      ws.onMessage((data) => {
        const message = JSON.parse(String(data));
        const isOwner = socket.ownerTab !== null && socket.ownerTab === socket.shown;
        fixture.browserMessages.push({ id, isOwner, isOwnTab: shownTabOf(socket)?.owner === "you", shownTab: socket.shown, isAwaitingAck: socket.isAwaitingAck, ...message });
        receiveBrowserMessage(socket, message);
      });
      ws.onClose(() => {
        socket.isClosed = true;
      });
      sendBrowser(socket, { type: "ready", ...PAGE_SIZE });
      sendTabs(socket);
      for (const tab of browser.tabs) sendDriver(socket, tab);
      sendPage(socket);
      if (browser.closeReason) sendBrowser(socket, { type: "closed", reason: browser.closeReason });
    });
    await page.route("http://localhost:3000/**", (route) =>
      route.fulfill({
        contentType: "text/html",
        body: '<html><body style="font:16px system-ui;padding:30px;background:#eff5f1;color:#164633"><h2>Atlas preview</h2><p>Project preview fixture</p></body></html>',
      }),
    );
    await page.route(`${origin}/**`, async (route) => {
      const request = route.request(),
        url = new URL(request.url()),
        method = request.method();
      if (url.pathname.startsWith("/v2/") && fixture.isOffline) {
        fixture.failedOnPurpose.add(url.href);
        await route.abort("connectionrefused");
        return;
      }
      if (url.pathname === "/v2/launch") {
        assert.equal(method, "POST");
        assert.equal(request.headers().origin, origin);
        assert.equal(request.headers()["x-goblins-token"], undefined);
        const isRedeemed = fixture.launchCodes.delete(request.postDataJSON().code);
        if (!isRedeemed) fixture.failedOnPurpose.add(url.href);
        await route.fulfill(isRedeemed ? { json: { token: OWNER_TOKEN } } : { status: 403, json: { error: "launch code refused" } });
        return;
      }
      if (url.pathname.startsWith("/v2/")) {
        assert.equal(request.headers()["x-goblins-token"], OWNER_TOKEN);
        for (const [key, value] of url.searchParams) {
          assert.ok(!key.toLowerCase().includes("token"));
          assert.ok(!value.includes(OWNER_TOKEN));
        }
        const isSpeechUpload = method === "POST" && url.pathname.endsWith("/speech");
        const isAttachmentUpload = method === "POST" && /^\/v2\/chats\/[^/]+\/attachments\/[^/]+$/.test(url.pathname);
        const body = (method === "POST" && !isSpeechUpload && !isAttachmentUpload) || method === "PUT" ? request.postDataJSON() : undefined;
        if (body && url.pathname !== "/v2/ui-state") requests.push({ path: url.pathname, body });
        if (method === "GET") reads.push({ path: url.pathname, at: Date.now() });
        let value;
        const parts = url.pathname.split("/");
        if (parts[2] === "projects" && parts[4] === "quick-connect") {
          const project = projects.find(p => p.id === parts[3]);
          assert.ok(project, "Quick Connect must be project scoped");
          if (parts[5] === "workers") {
            assert.equal(method,"GET");
            value={workers:[],transport_available:false};
          } else {
            assert.equal(parts[5],"ssh");
            const hosts=sshProfiles.get(project.id) || [];
            if (parts.length===6 && method==="GET") value={hosts};
            else if(parts.length===6 && method==="POST") {
              assert.deepEqual(Object.keys(body).sort(),["hostname","id","label","port","username"]);
              assert.ok(!hosts.some(h=>h.profile.id===body.id));
              hosts.push({profile:body,enabled:true,attempts:[]});
              sshProfiles.set(project.id,hosts);
              value={hosts};
            } else {
              const host=hosts.find(h=>h.profile.id===parts[6]);
              assert.ok(host);
              assert.equal(method,"POST");
              if(parts[7]==="open") {
                assert.match(body.operation_id,/^ssh-[0-9a-f-]{36}$/);
                assert.equal(host.enabled,true);
                let session=sessions.find(s=>s.id===body.operation_id);
                if(!session) {
                  session={...sessions[0],id:body.operation_id,cwd:project.cwd,launch_state:"queued",address:null,reservation_held:false,terminal:null};
                  sessions.push(session);
                  host.attempts.unshift({id:session.id,state:"queued",session_exists:true});
                }
                value={session};
              } else {
                assert.equal(parts[7],"revoke");
                host.enabled=false;
                value={revoked:true,running_sessions_changed:false};
              }
            }
          }
        }
        else if (parts[2] === "phone" && fixture.phone) {
          const reply = answerPhone(fixture.phone, method, parts, body);
          if (reply.error) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: reply.status, json: { error: reply.error } });
            return;
          }
          value = reply.value;
        }
        else if (parts[2] === "keys" && parts.length === 4 && method === "POST" && fixture.ownerCards) {
          assert.deepEqual(Object.keys(body), ["secret"]);
          fixture.ownerCards.savedSecrets.push({ provider: parts[3], secret: body.secret });
          fixture.ownerCards.cards = fixture.ownerCards.cards.filter((card) => !(card.kind === "key" && card.need.provider === parts[3]));
          value = { key: { provider: parts[3], provider_name: parts[3], is_set: true, used_for: [], updated_at_ms: Date.now() } };
        }
        else if (parts[2] === "projects" && parts[4] === "environment" && parts.length === 6 && method === "POST" && fixture.ownerCards) {
          assert.deepEqual(Object.keys(body).sort(), ["agent_ids", "is_secret", "value"]);
          assert.equal(body.is_secret, true);
          fixture.ownerCards.savedSecrets.push({ project: parts[3], variable: parts[5], secret: body.value, agent_ids: body.agent_ids });
          fixture.ownerCards.cards = fixture.ownerCards.cards.filter((card) => !(card.kind === "key" && card.need.variable === parts[5]));
          value = { variable: { name: parts[5], updated_at_ms: Date.now(), agent_ids: [], is_secret: true } };
        }
        else if (parts[2] === "cards" && fixture.ownerCards) {
          const reply = answerOwnerCards(fixture.ownerCards, method, parts, body);
          if (reply.error) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: reply.status, json: { error: reply.error } });
            return;
          }
          value = reply.value;
        }
        else if ((parts[2] === "decision-model" || (parts[2] === "tasks" && parts[4] === "route" && parts.length === 5)) && fixture.decisionModel) {
          const reply = answerDecisionModel(fixture.decisionModel, method, parts, body, url);
          if (reply.error) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: reply.status, json: { error: reply.error } });
            return;
          }
          value = reply.value;
        }
        else if (url.pathname === "/v2/shows" && method === "GET" && fixture.shows) {
          const after = Number(url.searchParams.get("after_seq"));
          const shown = fixture.shows.records.filter((show) => show.seq > after);
          value = { shows: shown.map((show) => ({ ...show, in_chat: show.in_chat && fixture.away.switch.state === "off" })), quiet: fixture.shows.quiet };
        } else if (url.pathname === "/v2/shows/quiet" && method === "PUT" && fixture.shows) {
          assert.deepEqual(Object.keys(body), ["quiet"]);
          fixture.shows.quiet = body.quiet;
          value = { quiet: fixture.shows.quiet };
        } else if (parts[2] === "shows" && parts[3] === "pictures" && parts.length === 5 && method === "GET" && fixture.shows?.pictures.has(parts[4])) {
          const bytes = fixture.shows.pictures.get(parts[4]);
          const picture = pictureOf(bytes);
          await route.fulfill({ status: 200, body: bytes, headers: { "content-type": picture.type, "x-goblins-sha256": parts[4], "x-goblins-image-width": String(picture.width), "x-goblins-image-height": String(picture.height) } });
          return;
        }
        else if (url.pathname === "/v2/acp/permissions") value = { permissions: fixture.permissions };
        else if (parts[2] === "chats" && parts[4] === "turns" && parts[6] === "permissions" && method === "POST") {
          const permission = fixture.permissions.find(p => p.chat_id === parts[3] && p.turn_id === parts[5] && p.id === parts[7]);
          assert.ok(permission, "permission decisions must name a waiting request");
          if (permission === acpPermission) assert.deepEqual(body, {option_index: 0});
          fixture.permissions = fixture.permissions.filter(p => p !== permission);
          fixture.permissionChoice = body;
          value = {decision: body, provider_execution_confirmed: false};
        }
        else if (parts[2] === "portfolio" && parts[3] === "proposals" && parts[5] === "revise" && method === "POST" && fixture.isServingRevisions) {
          const summary = fixture.proposals.find(p => p.id === parts[4]);
          assert.ok(summary, "only a listed proposal can be sent back");
          assert.deepEqual(Object.keys(body).sort(), ["notes", "operation_id", "revision"], "notes travel with the revision they were made on");
          if (summary.state !== "pending" || body.revision !== summary.revision) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: "the proposal changed since it was shown" } });
            return;
          }
          summary.state = "revising";
          summary.resolved_at_ms = Date.now();
          value = { proposal: { id: summary.id, state: summary.state, revision: summary.revision } };
        }
        else if (parts[2] === "portfolio" && parts[3] === "proposals" && parts.length === 6 && method === "POST" && !isUnservedRoute(url.href)) {
          const summary = fixture.proposals.find(p => p.id === parts[4]);
          assert.ok(summary, "only a listed proposal can be answered");
          assert.ok(["approve", "decline"].includes(parts[5]));
          const answer = parts[5] === "approve" ? "approved" : "declined";
          if (answer === "declined") {
            assert.deepEqual(Object.keys(body).filter(key => key !== "note"), [], "a decline carries only a note");
            if (body.note !== undefined) assert.ok(typeof body.note === "string" && body.note.trim() && Buffer.byteLength(body.note) <= 512, "a decline note is 1 to 512 bytes");
          }
          if (summary.state !== "pending" && summary.state !== answer) {
            await route.fulfill({ status: 400, json: { error: `proposal was already ${summary.state}` } });
            return;
          }
          let plan = null;
          if (summary.state === "pending") {
            summary.state = answer;
            summary.resolved_at_ms = Date.now();
            if (body.note !== undefined) summary.note = body.note;
            if (answer === "approved") {
              plan = { id: summary.plan_id, title: summary.title, max_active: 1, deadline_ms: null, total_runs: 1, stopped: false, runs: [] };
              fixture.plans.push(plan);
            }
          }
          const { plan_id: _planId, title: _title, node_count: _count, project_ids: _projects, ...recorded } = summary;
          value = { proposal: { ...recorded, spec: fixture.proposalSpecs.get(summary.id) }, plan };
        }
        else if (url.pathname === "/v2/projects/atlas/speech" && isSpeechUpload) {
          fixture.speechUploads.push(request.postDataBuffer()?.byteLength ?? 0);
          value={entry:{id:"22222222-2222-4222-8222-222222222222",text:fixture.speech.heard,created_at_ms:Date.now()}};
        }
        else if (url.pathname === "/v2/projects/atlas/speech") {
          assert.equal(method,"GET");
          value={status:{configuration_ready:fixture.speech.isReady,engine:"sherpa-onnx-offline",message:fixture.speech.isReady?"Local speech is ready.":"Local speech model is not configured."},
            entries:[{id:"11111111-1111-4111-8111-111111111111",text:"Check the test suite",created_at_ms:1000}]};
        }
        else if (parts[2] === "mcp" && parts[3] === "servers" && parts[5] === "oauth")
          value = answerConnectorOAuth(fixture, method, parts, body);
        else if (url.pathname === "/v2/mcp/operations")
          value = {
            operations: operations.filter(
              (operation) =>
                operation.project_id === url.searchParams.get("project_id"),
            ),
          };
        else if (parts[2] === "mcp" && parts[5] === "operations")
          value = {
            operation: operations.find(
              (operation) => operation.operation_id === parts[6],
            ),
          };
        else if (url.pathname === "/v2/tasks" && method === "GET")
          value = { tasks };
        else if (url.pathname === "/v2/tasks" && method === "POST") {
          const task = {
            id: body.id,
            project_id: body.project_id,
            title: body.title,
            state: "preparing",
            worktree: null,
            worktree_project_id: "atlas-worktree",
            steps: [],
            repairs_used: 0,
            repairs_by_signature: {},
            freshness_restarts: 0,
            gate_id: null,
            verified_fingerprint: null,
            plan: null,
            review: null,
            cleanup: "retained",
            last_error: null,
            created_at_ms: 0,
            updated_at_ms: 0,
          };
          tasks.push(task);
          value = { task };
        } else if (parts[2] === "tasks" && parts[4] === "cancel") {
          const task = tasks.find((t) => t.id === parts[3]);
          task.state = "cancelled";
          value = { task };
        } else if (parts[2] === "tasks" && parts[4] === "cleanup") {
          const task = tasks.find((t) => t.id === parts[3]);
          task.cleanup = "removed";
          value = { task };
        } else if (parts[2] === "tasks" && parts[4] === "resume") {
          const task = tasks.find((t) => t.id === parts[3]);
          assert.equal(task.state, "needs_attention");
          task.state = body.instruction ? "repairing" : "verifying";
          if (body.reset_repair_budget)
            task.repair_epoch = (task.repair_epoch || 0) + 1;
          value = { task };
        } else if (parts[2] === "project-folders") {
          value = answerFolders(fixture, url, method, body);
          if (value === undefined) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 400, json: { error: "that folder does not exist" } });
            return;
          }
        } else if (url.pathname === "/v2/projects" && method === "GET")
          value = { projects };
        else if (url.pathname === "/v2/projects" && method === "POST") {
          if (fixture.projectRegisterError) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 500, json: { error: fixture.projectRegisterError } });
            return;
          }
          projects.push({ ...body, created_at_ms: 0 });
          value = { project: projects.at(-1) };
        } else if (url.pathname === "/v2/sessions" && method === "GET")
          value = { sessions };
        else if (url.pathname === "/v2/sessions" && method === "POST") {
          if (fixture.sessionStartRefusal) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: fixture.sessionStartRefusal } });
            return;
          }
          const session = {
            ...sessions[0],
            ...body,
            launch_state: "queued",
            address: null,
            reservation_held: false,
          };
          sessions.push(session);
          value = { session };
        } else if (url.pathname === "/v2/resources") value = resources;
        else if (url.pathname === "/v2/ui-state" && method === "GET") value = { entries: Object.fromEntries(fixture.uiState), revisions: Object.fromEntries([...fixture.uiVersions].map(([key, change]) => [key, change.writer + ":" + change.sequence])) };
        else if (url.pathname === "/v2/ui-state" && method === "PUT") {
          if (fixture.isRefusingUiState) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 503, json: { error: "the engine is stopping and takes no new work" } });
            return;
          }
          assert.deepEqual(Object.keys(body).sort(), ["base", "key", "sequence", "value", "writer"]);
          const previous = fixture.uiVersions.get(body.key);
          const revision = previous ? previous.writer + ":" + previous.sequence : "";
          if (body.base !== revision && !(previous?.writer === body.writer && previous.base === body.base && previous.sequence < body.sequence)) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: "another window saved this entry" } });
            return;
          }
          fixture.uiVersions.set(body.key, body);
          if (body.value === "") fixture.uiState.delete(body.key);
          else fixture.uiState.set(body.key, body.value);
          await route.fulfill({ status: 204, body: "" });
          return;
        }
        else if (url.pathname === "/v2/workflows" && method === "GET")
          value = { workflows };
        else if (url.pathname === "/v2/workflows" && method === "POST") {
          value = { workflow: { id: body.id, ...body.spec } };
        } else if (url.pathname.endsWith("/approve")) {
          workflows[0].state = "succeeded";
          workflows[0].nodes[0].state = "approved";
          value = { workflow: workflows[0] };
        } else if (url.pathname === "/v2/catalog" && method === "GET")
          value = catalog;
        else if (url.pathname === "/v2/doctor") value = {
          version: "0.1.0",
          platform: "linux",
          architecture: "x86_64",
          runtime: { name: "herdr-core", required_version: "0.1.23", protocol_generation: 1 },
          resources: {
            snapshot: { measured_at_ms: 0, total_memory_bytes: 16_000_000_000, available_memory_bytes: 9_600_000_000, logical_cpus: 8, cpu_usage_percent: null, disk_path: "/state", disk_mount: null, disk_available_bytes: 120_000_000_000, measurement_scope: "host", notes: [] },
            policy: { host_memory_reserve_bytes: 1_073_741_824, host_memory_reserve_percent: 25, memory_budget_bytes: null, cpu_slot_budget: null, max_concurrent_jobs: 4, disk_floor_bytes: 1_073_741_824, max_snapshot_age_ms: 5_000 },
            budget: { host_memory_reserve_bytes: 4_000_000_000, memory_budget_bytes: null, memory_reserved_bytes: 0, memory_available_for_jobs_bytes: 5_600_000_000, cpu_slot_budget: 7, cpu_slots_reserved: 0, active_jobs: 0, max_concurrent_jobs: 4, disk_reserved_bytes: 0, disk_available_for_jobs_bytes: 118_926_258_176 },
            enforcement: { available: false, backend: null, reason: "systemd-run is not on this computer", systemd_run: null, systemctl: null },
            active_jobs: 0,
            queued_jobs: 0,
          },
          dictation: { configuration_ready: false, engine: "sherpa-onnx-offline", message: "not configured" },
          features: { acp_driver: true, remote_execution_nodes: false },
          catalog_revision: catalog.revision,
          harnesses: [{
            project_id: "atlas",
            routing: { catalog_revision: catalog.revision, project_dir: "/projects/atlas", selected_profile_id: "claude-code", candidates: [] },
            error: null,
            acp_catalog_revision: catalog.revision,
            acp_qualification: "configuration_only",
            acp_profiles: [{
              profile_id: "acp-fixture", label: "Fixture ACP", vendor: "custom", protocol: "acp",
              eligible: false, rank: 0, declared_capabilities: ["structured_chat"],
              effective_capabilities: [],
              reasons: [{code: "disabled", severity: "blocker", message: "Profile is disabled."}],
            }],
            acp_error: null,
          }],
        };
        else if (url.pathname === "/v2/catalog" && method === "POST") {
          assert.equal(body.expected_revision, catalog.revision);
          catalog.document = body.document;
          catalog.revision++;
          value = catalog;
        } else if (url.pathname === "/v2/chats" && method === "GET")
          value = { chats };
        else if (parts[2] === "chats" && parts.length === 4 && method === "GET") {
          const chat = chats.find((c) => c.id === parts[3]);
          assert.ok(chat, "only a listed chat can be read");
          value = { chat };
        }
        else if (url.pathname === "/v2/chats" && method === "POST") {
          const chat = {
            id: body.id,
            title: body.title,
            kind: "claude_code",
            cwd: projects.find((p) => p.id === body.project_id).cwd,
            model: null,
            created_at_ms: 0,
            updated_at_ms: Date.now(),
            turns: [],
            takeovers: [],
          };
          chats.push(chat);
          value = { chat };
        } else if (isAttachmentUpload) {
          const refusal = fixture.isServingAttachments ? fixture.attachmentRefusal : "";
          if (refusal !== null) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill(refusal ? { status: 409, json: { error: refusal } } : { status: 405, body: "" });
            return;
          }
          const bytes = request.postDataBuffer() ?? Buffer.alloc(0);
          const id = createHash("sha256").update(bytes).digest("hex");
          const isPicture = bytes.subarray(1, 4).toString("latin1") === "PNG" || (bytes[0] === 0xff && bytes[1] === 0xd8);
          if (isPicture && fixture.chatsTakingNoPictures.has(parts[3])) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 400, json: { error: "this agent does not take pictures" } });
            return;
          }
          const kind = isPicture ? "image" : bytes.includes(0) ? "file" : "text";
          const name = request.headers()["x-goblins-file-name"];
          fixture.attachmentUploads.push({ chat: parts[3], operation: parts[5], id, name, text: kind === "text" ? bytes.toString("utf8") : null });
          value = { attachment: { id, name, kind, bytes: bytes.byteLength, created_at_ms: 0 } };
        } else if (parts[2] === "chats" && parts[4] === "queue" && method === "POST") {
          const chat = chats.find(c => c.id === parts[3]);
          chat.message_queue ||= [];
          if (parts.length === 5 && fixture.queueRefusal) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 422, contentType: "text/plain", body: fixture.queueRefusal });
            return;
          }
          if (parts.length === 5) {
            for (const id of body.attachments ?? []) assert.ok(fixture.attachmentUploads.some((upload) => upload.id === id && upload.chat === chat.id), "a message names only files uploaded to its own conversation");
            const message = {id:body.id,text:body.text,state:"pending",revision:1,priority:0,created_at_ms:0,updated_at_ms:0};
            if (chat.turns.some(t => ["running","queued","cancelling","uncertain"].includes(t.state)) ||
                chat.takeovers.some(t => ["running","queued","cancelling","uncertain"].includes(t.state))) {
              message.blocked_reason = "Waiting for the goblin to finish its current turn.";
              chat.message_queue.push(message);
            } else {
              chat.turns.push({...message,state:fixture.nextTurnState,session_id:"api-cleanup",provider_session_id:"fixture-provider-session"});
              message.state = "dispatched";
            }
            value = {message};
          } else {
            const message = chat.message_queue.find(m => m.id === parts[5]);
            if (!message || body.expected_revision !== message.revision) {
              fixture.failedOnPurpose.add(url.href);
              await route.fulfill({ status: 409, json: { error: "message changed or was already dispatched; refresh before editing" } });
              return;
            }
            message.revision++;
            if (body.action === "edit") message.text = body.text;
            if (body.action === "send_next") message.priority++;
            if (body.action === "cancel") {
              message.state = "cancelled";
              chat.message_queue = chat.message_queue.filter(m => m.id !== message.id);
            }
            value = {message};
          }
        } else if (parts[2] === "chats" && parts[4] === "turns" && parts[6] === "cancel" && method === "POST") {
          const turn = chats.find((c) => c.id === parts[3]).turns.find((t) => t.id === parts[5]);
          assert.ok(["queued", "running"].includes(turn.state), "only an active turn can be cancelled");
          turn.state = "cancelled";
          value = { turn };
        } else if (parts[2] === "chats" && parts[4] === "turns" && parts[6] === "steer" && method === "POST") {
          const steering = chats.find((c) => c.id === parts[3]).live_steering;
          const repeated = steering.operations.find((operation) => operation.id === body.id);
          if (repeated) value = { steer: repeated };
          else {
            assert.ok(steering.available && steering.turn_id === parts[5], "a message is sent now only into a turn the engine offers live steering for");
            const operation = { id: body.id, turn_id: parts[5], state: "pending" };
            steering.operations.push(operation);
            steering.available = false;
            value = { steer: operation };
          }
        } else if (
          parts[2] === "chats" &&
          parts[4] === "turns" &&
          parts.length === 5 &&
          method === "POST"
        ) {
          const chat = chats.find((c) => c.id === parts[3]);
          const turn = {
            id: body.id,
            text: body.text,
            session_id: "api-cleanup",
            state: "completed",
            provider_session_id: "fixture-provider-session",
            created_at_ms: 0,
            updated_at_ms: 0,
          };
          chat.turns.push(turn);
          value = { turn };
        } else if (parts[2] === "chats" && parts[4] === "takeover") {
          const chat = chats.find((c) => c.id === parts[3]);
          const takeover = {
            operation_id: body.operation_id,
            session_id: "interactive-takeover",
            provider_session_id: "fixture-provider-session",
            state: "running",
            exit_code: null,
            error: null,
            created_at_ms: 0,
            updated_at_ms: 0,
          };
          chat.takeovers.push(takeover);
          sessions.push({
            ...sessions[0],
            id: takeover.session_id,
            unresolved_operations: [],
          });
          value = { takeover };
        } else if (
          parts[2] === "chats" &&
          parts[4] === "takeovers" &&
          parts[6] === "cancel"
        ) {
          const takeover = chats
            .find((chat) => chat.id === parts[3])
            .takeovers.find((item) => item.operation_id === parts[5]);
          takeover.state = "cancelled";
          value = { takeover };
        } else if (parts[2] === "chats" && ["events","agui"].includes(parts.at(-1))) {
          const stock = [
            {
              seq: 1,
              turn_id: parts[5],
              kind: "text_delta",
              text: "I checked the project. ",
              data: {},
              created_at_ms: 0,
            },
            {
              seq: 2,
              turn_id: parts[5],
              kind: "tool_end",
              text: "cargo check",
              data: { exit_code: 0 },
              created_at_ms: 0,
            },
            {
              seq: 3,
              turn_id: parts[5],
              kind: "message",
              text: "I checked the project.\n\nThe controller and web workspace are connected.\n\n### Next steps\n\n- Review the pending changes.\n- Run the project's verification command.\n- Create a draft pull request when you're ready.\n\nThe active terminal is available in its own tile.\n\n```goblin-ui\n{\"version\":1,\"kind\":\"metrics\",\"title\":\"Verification summary\",\"items\":[{\"label\":\"Fixture tests\",\"value\":\"203\",\"note\":\"Sample data\"}]}\n```\n\n```goblin-ui\n{\"version\":1,\"kind\":\"choice\",\"title\":\"Choose next step\",\"options\":[\"Inspect the diff\",\"Run checks\"]}\n```" + "\n\n```a2ui\n" + a2uiPreview + "\n```" + "\n\n" + "```goblin-ui\n{\"version\":1,\"kind\":\"bar\",\"title\":\"Verification timings\",\"unit\":\"seconds\",\"items\":[{\"label\":\"Build\",\"value\":8},{\"label\":\"Review\",\"value\":12}]}\n```\n\n```goblin-ui\n{\"version\":1,\"kind\":\"diagram\",\"title\":\"Execution map\",\"nodes\":[{\"id\":\"controller\",\"label\":\"Controller\",\"x\":5,\"y\":40},{\"id\":\"worker\",\"label\":\"Worker\",\"x\":85,\"y\":40}],\"edges\":[{\"from\":\"controller\",\"to\":\"worker\"}]}\n```\n\n```goblin-ui\n{\"version\":1,\"kind\":\"drawing\",\"title\":\"Workflow sketch\",\"strokes\":[{\"tone\":\"accent\",\"points\":[{\"x\":10,\"y\":10},{\"x\":90,\"y\":90}]}]}\n```",
              data: {},
              created_at_ms: 0,
            },
          ];
          const all = fixture.turnEvents.get(parts[5]) ?? (fixture.isScriptingTurns ? [] : stock);
          if (parts.at(-1)==="agui") {
            const after=Number(request.headers()["last-event-id"] ?? 0);
            fixture.observations.push({turn:parts[5],after});
            const row=all.find(event=>event.seq===after+1);
            const messageId=`${parts[3]}:${parts[5]}:text:${row?.seq}`;
            const frames=[{type:"RUN_STARTED",threadId:parts[3],runId:parts[5]}];
            if (row?.kind==="text_delta"&&row.text) frames.push(
              {type:"TEXT_MESSAGE_START",messageId,role:"assistant"},
              {id:row.seq,type:"TEXT_MESSAGE_CONTENT",messageId,delta:row.text,rawEvent:row});
            else if (row) frames.push({id:row.seq,type:"RAW",source:"goblins.journal",event:row});
            await route.fulfill({contentType:"text/event-stream",body:frames.map(({id,...frame})=>(id?`id: ${id}\n`:"")+"data: "+JSON.stringify(frame)+"\n\n").join("")});
            return;
          }
          value = {
            events: all.filter(
              (event) => event.seq > Number(url.searchParams.get("after_seq")),
            ),
          };
        } else if (url.pathname.endsWith("/terminal/ticket")) {
          if (body.observe) observedSessions.add(parts[3]);
          else observedSessions.delete(parts[3]);
          value = {
            ticket: `fixture-ticket-${requests.length}`,
            protocol: "goblins-terminal",
            path: `/v2/sessions/${parts[3]}/terminal/ws`,
            observe: body.observe,
          };
        } else if (url.pathname === "/v2/browsers/sites" && method === "GET" && fixture.sites) {
          value = fixture.sites.list;
        } else if (parts[2] === "browsers" && parts[3] === "sites" && parts[4] === "pictures" && parts.length === 6 && method === "GET" && fixture.sites?.pictures.has(parts[5])) {
          const bytes = fixture.sites.pictures.get(parts[5]);
          const picture = pictureOf(bytes);
          await route.fulfill({ status: 200, body: bytes, headers: { "content-type": picture.type, "x-goblins-sha256": parts[5], "x-goblins-image-width": String(picture.width), "x-goblins-image-height": String(picture.height) } });
          return;
        } else if (parts[2] === "browsers" && parts[4] === "ticket" && method === "POST" && fixture.browsers) {
          if (!fixture.browsers.has(decodeURIComponent(parts[3]))) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: "no browser is running for this project" } });
            return;
          }
          value = { ticket: `fixture-ticket-${requests.length}`, path: `/v2/browsers/${parts[3]}/ws` };
        } else if (url.pathname.endsWith("/read"))
          value = {
            text: `Snapshot of ${parts[3]}`,
            complete: true,
            how: "history",
          };
        else if (
          url.pathname.endsWith("/send") ||
          url.pathname.endsWith("/interrupt")
        )
          value = { status: "idle" };
        else if (url.pathname.endsWith("/acknowledge")) {
          sessions.find((s) => s.id === parts[3]).unresolved_operations = [];
          value = { session: sessions.find((s) => s.id === parts[3]) };
        } else if (parts[2] === "projects" && parts[4] === "files") {
          if (!fixture.isServingFiles) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 404, json: { error: "not found" } });
            return;
          }
          const listed = fixture.projectFiles.get(parts[3]) ?? ["README.md", "diagram.png", "src/main.rs", "Cargo.toml"];
          value = { files: listed.map((file) => ({ path: file, kind: "file" })), truncated: false };
        } else if (parts[2] === "projects" && ["file", "image"].includes(parts[4]) && method === "GET" && fixture.fileRefusals.has(url.searchParams.get("path"))) {
          fixture.failedOnPurpose.add(url.href);
          await route.fulfill({ status: 400, json: { error: fixture.fileRefusals.get(url.searchParams.get("path")) } });
          return;
        } else if (parts[2] === "projects" && parts[4] === "image") {
          const bytes = fixture.pictures.get(url.searchParams.get("path")) ?? Buffer.from(PIXEL_PNG, "base64");
          const picture = pictureOf(bytes);
          await route.fulfill({ status:200, body:bytes, headers: {
            "content-type":picture.type, "x-goblins-sha256":digestOf(bytes),
            "x-goblins-image-width":String(picture.width),"x-goblins-image-height":String(picture.height),
          }});
          return;
        }
        else if (parts[2] === "projects" && parts[4] === "file" && method === "GET") {
          const content = fixture.fileContents.get(url.searchParams.get("path")) ?? README;
          value = { path: url.searchParams.get("path"), content, sha256: digestOf(content) };
        } else if (parts[2] === "projects" && parts[4] === "file" && method === "POST") {
          if (!fixture.editing.get(parts[3])) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 405, body: "" });
            return;
          }
          const current = fixture.fileContents.get(body.path) ?? README;
          if (digestOf(current) !== body.expected_sha256) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: "file changed since it was read" } });
            return;
          }
          fixture.fileContents.set(body.path, body.content);
          gates.forEach((gate) => {
            if (gate.project_id === parts[3]) gate.status = "stale";
          });
          value = { file: { path: body.path, content: body.content, sha256: digestOf(body.content) } };
        }
        else if (parts[2] === "projects" && parts[4] === "changes")
          value = fixture.changes.get(parts[3]) ?? {
            head: fixture.head,
            branch: "feature/workspace",
            summary: " M src/main.rs",
            diff: "diff --git a/src/main.rs b/src/main.rs\n@@ -1 +1 @@\n-fn old() {}\n+fn workspace() {}",
            truncated: false,
          };
        else if (parts[2] === "projects" && parts[4] === "history" && method === "GET" && fixture.history.has(parts[3])) {
          const commits = fixture.history.get(parts[3]);
          const commit = commits.find((candidate) => candidate.id === parts[5]);
          if (parts[6] === "file") {
            assert.ok(commit);
            value = { content: fixture.fileContents.get(url.searchParams.get("path")) };
          } else value = parts.length === 5 ? { commits, truncated: false } : { commit, diff: fixture.commitDiffs.get(parts[5]) ?? "", truncated: false };
        } else if (parts[2] === "projects" && parts[4] === "permissions" && fixture.editing.has(parts[3])) value = { can_edit_files: fixture.editing.get(parts[3]) };
        else if (parts[2] === "projects" && parts[4] === "notes" && method === "GET" && fixture.notes.has(parts[3])) value = { notes: fixture.notes.get(parts[3]) };
        else if (parts[2] === "projects" && parts[4] === "notes" && method === "POST" && fixture.notes.has(parts[3])) {
          const note = { id: body.operation_id, path: body.path, line: body.line, end_line: body.end_line, text: body.text, head: body.head, created_at_ms: Date.now() };
          fixture.notes.get(parts[3]).push(note);
          value = { note };
        }
        else if (
          parts[2] === "projects" &&
          parts[4] === "context" &&
          method === "GET"
        )
          value = { entries: context };
        else if (
          parts[2] === "projects" &&
          parts[4] === "context" &&
          method === "POST"
        ) {
          const existing = context.findIndex((e) => e.id === body.id);
          const entry = { ...body, updated_at_ms: Date.now() };
          if (existing >= 0) context[existing] = entry;
          else context.push(entry);
          value = { entry };
        } else if (parts[2] === "projects" && parts[4] === "gates" && parts.length === 6 && method === "GET") {
          const gate = gates.find((candidate) => candidate.project_id === parts[3] && candidate.id === parts[5]);
          assert.ok(gate, "only a gate the project ran can be read");
          value = { gate };
        } else if (
          parts[2] === "projects" &&
          parts[4] === "gates" &&
          method === "GET"
        )
          value = { gates: gates.filter((gate) => gate.project_id === parts[3]) };
        else if (
          parts[2] === "projects" &&
          parts[4] === "gates" &&
          method === "POST"
        ) {
          const gate = {
            id: body.id,
            project_id: parts[3],
            session_id: "format-check",
            status: "passed",
            command: body.argv,
            verified_fingerprint: "fixture-tree",
            head: fixture.head,
            created_at_ms: Date.now(),
            updated_at_ms: Date.now(),
            error: null,
          };
          gates.push(gate);
          value = { gate };
        } else if (
          parts[2] === "projects" &&
          ["commit", "ship", "merge"].includes(parts[4])
        ) {
          const kind = parts[4];
          if (method === "GET") {
            const record = deliveryRecords[kind].find(
              (record) => record.operation_id === parts[5],
            );
            if (!record) {
              await route.fulfill({
                status: 404,
                json: { error: "operation not found" },
              });
              return;
            }
            value = { [kind]: record };
          } else {
            let record;
            if (kind === "commit") {
              fixture.head = "c0ffee4567890";
              gates.forEach((gate) => {
                gate.status = "stale";
              });
              record = {
                operation_id: body.operation_id,
                project_id: parts[3],
                branch: body.branch,
                state: "committed",
                head: fixture.head,
                fingerprint: body.expected_fingerprint,
                error: null,
                fence: 1,
                created_at_ms: Date.now(),
              };
            } else if (kind === "ship")
              record = {
                operation_id: body.operation_id,
                project_id: parts[3],
                gate_id: body.gate_id,
                head: fixture.head,
                state: "created",
                url: "https://example.org/pull/42",
                error: null,
                created_at_ms: Date.now(),
                fence: 2,
              };
            else
              record = {
                operation_id: body.operation_id,
                project_id: parts[3],
                gate_id: body.gate_id,
                head: body.expected_head,
                state: "merged",
                url: "https://example.org/pull/42",
                auto: body.auto,
                error: null,
                fence: 3,
                created_at_ms: Date.now(),
              };
            deliveryRecords[kind].push(record);
            value = { [kind]: record };
          }
        } else if (parts[2] === "projects" && parts[4] === "task-skills" && method === "GET") {
          assert.ok(projects.some((project) => project.id === parts[3]));
          value = { skills: [
            { name: "project-check", stages: ["plan"], sha256: "a".repeat(64), automatic: true },
            { name: "implementation-hygiene", stages: ["implement", "repair"], sha256: "b".repeat(64), automatic: true },
            { name: "independent-review", stages: ["review"], sha256: "c".repeat(64), automatic: true },
            ...(parts[3] === "atlas" ? [{ name: "atlas-conventions", stages: ["implement"], sha256: "d".repeat(64), automatic: false }] : []),
          ] };
        } else if (url.pathname === "/v2/portfolio/ceo" && method === "GET") value = { ceo: fixture.ceoFixture, wake: fixture.wake };
        else if (url.pathname === "/v2/portfolio/ceo/setup" && method === "POST") {
          assert.deepEqual(Object.keys(body).sort(), ["profile_id", "project_id"]);
          const project = projects.find((p) => p.id === body.project_id);
          assert.ok(project, "the CEO is set up in a registered project");
          const isReadyAgent = fixture.agents?.agents.some((agent) => agent.id === body.profile_id && agent.state === "ready");
          assert.ok(isReadyAgent || catalog.document.harnesses.some((harness) => harness.id === body.profile_id), "the CEO runs on a ready agent's profile");
          if (!fixture.ceoFixture) {
            const chat = { id: "ceo-setup-chat", title: "Goblin CEO", kind: "claude_code", cwd: project.cwd, model: null, created_at_ms: Date.now(), updated_at_ms: Date.now(), turns: [], takeovers: [] };
            chats.push(chat);
            fixture.ceoFixture = { project_id: project.id, chat_id: chat.id };
          }
          value = { ceo: fixture.ceoFixture };
        } else if (url.pathname === "/v2/portfolio/ceo/start" && method === "POST") {
          assert.deepEqual(body, fixture.ceoFixture, "the CEO is started as it was assigned");
          if (fixture.ceoStartError) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 500, json: { error: fixture.ceoStartError } });
            return;
          }
          const chat = chats.find((c) => c.id === body.chat_id);
          let turn = chat.turns.find((t) => t.id === "ceo-startup-v1");
          if (!turn) {
            turn = { id: "ceo-startup-v1", text: "Start the workshop.", session_id: "api-cleanup", state: fixture.nextTurnState, created_at_ms: Date.now(), updated_at_ms: Date.now() };
            chat.turns.push(turn);
          }
          value = { turn };
        } else if (url.pathname === "/v2/acp/registry" && method === "GET") value = { agents: fixture.registry };
        else if (url.pathname === "/v2/playbooks" && method === "GET") value = { playbooks: fixture.playbooks };
        else if (url.pathname === "/v2/updates" && method === "GET" && fixture.updates) value = fixture.updates;
        else if (parts[2] === "tasks" && parts[4] === "checks" && parts.length === 5 && method === "GET" && fixture.questChecks.has(parts[3])) value = fixture.questChecks.get(parts[3]);
        else if (parts[2] === "projects" && parts[4] === "rules" && parts[5] === "decisions" && method === "POST") {
          const cards = fixture.ownerCards.cards;
          const index = cards.findIndex((card) => card.kind === "review" && card.sha256 === body.sha256 && card.project_id === parts[3]);
          assert.ok(index >= 0);
          cards.splice(index, 1);
          value = { decision: body };
        }
        else if (parts[2] === "projects" && parts[4] === "rules" && parts.length === 5 && method === "GET" && fixture.rules.has(parts[3])) value = { rules: fixture.rules.get(parts[3]) };
        else if (parts[2] === "tasks" && parts[4] === "edits" && parts.length === 5 && method === "GET" && fixture.edits.has(decodeURIComponent(parts[3]))) value = fixture.edits.get(decodeURIComponent(parts[3]));
        else if (parts[2] === "git" && fixture.gitHosting) {
          const hosting = fixture.gitHosting;
          const listing = hosting.listing;
          const failure = hosting.routeFailures.get(url.pathname);
          if (failure) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: failure[0], json: { error: failure[1] } });
            return;
          }
          if (url.pathname === "/v2/git/pull-requests" && method === "GET") value = { pull_requests: listing.pull_requests, fetched_at_ms: listing.fetched_at_ms, error: listing.error };
          else if (url.pathname === "/v2/git/issues" && method === "GET") value = { issues: listing.issues, fetched_at_ms: listing.fetched_at_ms, error: listing.error };
          else if (url.pathname === "/v2/git/refresh" && method === "POST") {
            assert.deepEqual(body, {}, "a refresh carries nothing");
            hosting.refreshes += 1;
            hosting.listing = hosting.afterRefresh ?? listing;
            value = hosting.listing;
          } else if (parts[3] === "pull-requests" && parts[6] === "file" && method === "GET") {
            const page = hosting.pages.get(`${decodeURIComponent(parts[4])}/${parts[5]}`).page;
            assert.equal(url.searchParams.get("head"), page.head);
            value = { content: fixture.fileContents.get(url.searchParams.get("path")) };
          } else if (parts[3] === "pull-requests" && parts.length === 6 && method === "GET") {
            const key = `${decodeURIComponent(parts[4])}/${parts[5]}`;
            value = hosting.pages.get(key) ?? { page: null, fetched_at_ms: null, error: "GitHub has no such pull request" };
          } else throw new Error(`Unexpected fixture API: ${method} ${url.pathname}`);
        } else if (parts[2] === "merge-train" && parts.length === 3 && method === "GET" && fixture.trains) {
          assert.deepEqual([...url.searchParams.keys()], ["project"], "a train is asked for by its project alone");
          const projectId = url.searchParams.get("project");
          assert.ok(projects.some((project) => project.id === projectId), "only a registered project's train is read");
          value = fixture.trains.get(projectId) ?? { project_id: projectId, hold: null, entries: [], open_not_listed: 0 };
        } else if (parts[2] === "merge-train" && parts[4] === "remove" && parts.length === 5 && method === "POST" && fixture.trains) {
          assert.deepEqual(body, {}, "a removal carries nothing but the entry its address names");
          const id = decodeURIComponent(parts[3]);
          const train = [...fixture.trains.values()].find((candidate) => candidate.entries.some((entry) => entry.id === id));
          const entry = train?.entries.find((candidate) => candidate.id === id);
          const refusal = ["on", "unreadable"].includes(fixture.away.switch.state)
            ? [409, TRAIN_REMOVAL_REFUSED_WHILE_AWAY]
            : !entry
              ? [400, "no merge train entry has that id"]
              : !REMOVABLE_LANDINGS.has(entry.state)
                ? [400, "only a queued, verifying, merge-queued, uncertain or parked entry can be removed"]
                : null;
          if (refusal) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: refusal[0], json: { error: refusal[1] } });
            return;
          }
          const hasPossibleMerge = ["requested", "uncertain"].includes(entry.state) && fixture.possibleMerges.has(id);
          Object.assign(entry, { state: "removed", reason: hasPossibleMerge ? POSSIBLE_MERGE_REMOVAL : PLAIN_TRAIN_REMOVAL, note: null, deadline_ms: null });
          value = { entry: storedLanding(train.project_id, entry, hasPossibleMerge) };
        }
        else if (parts[2] === "portfolio" && parts[3] === "overlaps" && parts[5] === "decide" && parts.length === 6 && method === "POST" && fixture.edits.size > 0) {
          assert.deepEqual(Object.keys(body).sort(), ["continues", "reason"], "a decision carries the quest that continues and the reason alone");
          const id = decodeURIComponent(parts[4]);
          const overlaps = [...fixture.edits.values()].flatMap((record) => record.overlaps.filter((overlap) => overlap.id === id));
          assert.ok(overlaps.length > 0, "only a reported overlap is decided");
          const [overlap] = overlaps;
          assert.ok(overlap.quests.some((quest) => quest.task_id === body.continues), "the quest that continues is one of the two");
          const { decision } = overlap;
          const isOwners = decision?.decided_by === "owner";
          const isRepeated = decision !== null && decision.continues === body.continues && (!isOwners || decision.reason === body.reason);
          const refusal = fixture.overlapRefusals.get(id) ?? (isOwners && !isRepeated ? `this overlap was already decided: ${decision.continues} continues` : null);
          if (refusal) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: refusal } });
            return;
          }
          if (!isRepeated) for (const decided of overlaps) decided.decision = { continues: body.continues, decided_by: "owner", reason: body.reason, decided_at_ms: Date.now() };
          value = { overlap };
        }
        else if (parts[2] === "updates" && parts[5] === "apply" && method === "POST" && fixture.updates) {
          const update = fixture.updates.updates.find((u) => u.kind === parts[3] && u.id === parts[4]);
          assert.ok(update, "only a reported update can be applied");
          assert.match(body.operation_id, /^[0-9a-f-]{36}$/);
          update.state = "applying";
          value = { update };
        } else if (parts[2] === "setup" && fixture.setup) {
          if (method === "GET") fixture.setup.reads += 1;
          if (fixture.setup.isRefused) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 403, json: { error: "this is the desktop's alone; a phone cannot reach it" } });
            return;
          }
          if (method === "POST" && fixture.setup.gate) await fixture.setup.gate;
          if (method === "GET" && fixture.setup.readGate) await fixture.setup.readGate;
          value = answerSetup(fixture, url, method, body);
        } else if (url.pathname === "/v2/agents" && method === "GET" && fixture.agents) value = fixture.agents;
        else if (parts[2] === "agents" && parts.length === 4 && method === "GET" && fixture.agents) {
          const agent = fixture.agents.agents.find((candidate) => candidate.id === parts[3]);
          assert.ok(agent, "only an installed agent is read");
          value = { agent, installs: [], events: [] };
        } else if (parts[2] === "agents" && parts[4] === "sign-in-link" && parts.length === 5 && method === "GET" && fixture.agents) {
          value = { link: fixture.signInLinks?.get(parts[3]) ?? null };
        } else if (parts[2] === "agents" && parts.length === 5 && method === "POST" && fixture.agents) {
          assert.match(body.operation_id, /^[0-9a-f-]{36}$/);
          if (parts[4] === "install") {
            const offered = fixture.agents.available.find((agent) => agent.id === parts[3]);
            assert.ok(offered?.installable, "only an installable agent on offer is installed");
            fixture.agents.available = fixture.agents.available.filter((agent) => agent !== offered);
            const agent = { id: offered.id, name: offered.name, version: offered.version, state: "installed", reason: null, sign_in: null };
            fixture.agents.agents.push(agent);
            value = { agent };
          } else {
            assert.equal(parts[4], "sign-in");
            assert.deepEqual(Object.keys(body).filter((key) => key !== "method_id"), ["operation_id"], "a sign-in names its operation and at most a method, never an account");
            const agent = fixture.agents.agents.find((candidate) => candidate.id === parts[3]);
            assert.equal(agent?.state, "needs_sign_in", "only an agent that needs a sign-in is signed in");
            const { sign_in, methods = [] } = fixture.answerSignIn(agent, body);
            value = { agent, sign_in, methods };
          }
        }
        else if (url.pathname === "/v2/orchestration/diagnostics") value = { enabled: true, hits: 8, sqlite_reads: 2, redis_errors: 0, rejected_values: 0, busy_fallbacks: 0 };
        else if (url.pathname === "/v2/portfolio/plans" && method === "GET") value = { plans: fixture.plans };
        else if (url.pathname === "/v2/portfolio/plans" && method === "POST") {
          const plan = { id: body.id, title: body.title, max_active: body.max_active, deadline_ms: null, total_runs: 1, stopped: false, runs: [] };
          fixture.plans.push(plan);
          value = { plan };
        }
        else if (url.pathname === "/v2/portfolio/proposals") value = { proposals: fixture.proposals };
        else if (parts[2] === "portfolio" && parts[3] === "proposals" && parts.length === 5) {
          const summary = fixture.proposals.find(p => p.id === parts[4]);
          assert.ok(summary, "a proposal must be listed before it is opened");
          const { plan_id: _planId, title: _title, node_count: _count, project_ids: _projects, ...recorded } = summary;
          value = { proposal: { ...recorded, spec: fixture.proposalSpecs.get(summary.id) } };
        }
        else if (url.pathname === "/v2/dispatch/quotas") value = { accounts: [] };
        else if (url.pathname === "/v2/mobile/devices") value = { origin: null, devices: [] };
        else if (url.pathname === "/v2/questions") value = { questions: [question] };
        else if (url.pathname === "/v2/projects/atlas/questions/release-order/answer") {
          if (body.correction !== undefined) {
            question.corrections ??= [];
            assert.equal(body.expected_revision, question.corrections.length + 1);
            question.corrections.push({ revision: body.expected_revision + 1, text: body.correction, created_at_ms: Date.now() });
          } else {
            for (const id of body.attachments ?? []) assert.ok(fixture.attachmentUploads.some((upload) => upload.id === id && upload.chat === question.chat_id));
            question.answer = body.answer ?? body;
          }
          value = { recorded: true };
        } else if (url.pathname === "/v2/approvals") value = { approvals };
        else if (url.pathname.endsWith("/decide")) {
          const approval = approvals.find((a) => a.operation_id === parts[3]);
          approval.state = "complete";
          value = {
            ...approval,
            state: body.approve ? "complete" : "denied",
            result: {
              content: [{ type: "text", text: "Approved fixture operation" }],
            },
            error: null,
          };
        } else if (parts[2] === "mcp" && parts[5] === "tools" && method === "GET") {
          assert.equal(url.searchParams.get("project_id"), "atlas");
          value = {
            tools: [
              {
                name: "browser_snapshot",
                description: "Read the browser accessibility tree.",
                inputSchema: { type: "object", properties: {} },
              },
            ],
          };
        } else if (
          (parts[2] === "mcp" && method === "POST") ||
          (parts[2] === "browser" && method === "POST")
        ) {
          assert.equal(body.project_id, "atlas");
          const result = {
            operation_id: body.operation_id,
            project_id: body.project_id,
            server_id: "browser-tools",
            tool: parts[2] === "browser" ? `browser_${body.action}` : parts[6],
            state: body.approved ? "complete" : "awaiting_approval",
            result: body.approved
              ? {
                  content: [
                    {
                      type: "text",
                      text: "# Browser snapshot\nMain: Atlas preview",
                    },
                  ],
                }
              : null,
            error: null,
          };
          operations.push(result);
          if (!body.approved)
            approvals.push({
              ...result,
              arguments: body.arguments || {},
              created_at_ms: Date.now(),
            });
          value = result;
        } else if (url.pathname === "/v2/away" && method === "GET") {
          value = { switch: fixture.away.staleSwitch ?? fixture.away.switch, records: [], raised_to_ceo: [], last_report: fixture.away.lastReport };
        } else if ((url.pathname === "/v2/away/on" || url.pathname === "/v2/away/off") && method === "POST") {
          fixture.away.staleSwitch = null;
          const refusal = url.pathname.endsWith("/on") ? fixture.away.turnOn() : fixture.away.turnOff();
          if (refusal) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 409, json: { error: refusal } });
            return;
          }
          value = { away: fixture.away.switch };
        } else if (url.pathname === "/v2/away/report" && method === "GET") {
          const report = fixture.away.reports.get(url.searchParams.get("stretch_id") ?? fixture.away.lastReport);
          if (!report) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: 404, json: { error: "no return report is saved" } });
            return;
          }
          const withChange = (decided) => ({ ...decided, changed_to: fixture.away.changes.get(decided.seq)?.text ?? null });
          value = { report: { ...report, decided_for_owner: report.decided_for_owner.map(withChange), decided_for_goblins: report.decided_for_goblins.map(withChange) } };
        } else if (parts[2] === "away" && parts[3] === "decisions" && parts[5] === "change" && parts.length === 6 && method === "POST") {
          assert.deepEqual(Object.keys(body), ["text"], "a change carries its text alone");
          const seq = Number(parts[4]);
          const existing = fixture.away.changes.get(seq);
          const refusal =
            fixture.away.switch.state === "unreadable"
              ? [409, awayUnreadable(fixture.away.switch.reason)]
              : !fixture.away.decision(seq)
                ? [404, "no Away decision has that number"]
                : !body.text.trim()
                  ? [400, "a change is 1 to 2000 bytes of text"]
                  : existing && existing.text !== body.text
                    ? [400, "this decision was already changed with other words"]
                    : null;
          if (refusal) {
            fixture.failedOnPurpose.add(url.href);
            await route.fulfill({ status: refusal[0], json: { error: refusal[1] } });
            return;
          }
          const change = existing ?? { seq: fixture.away.changes.size + 1, decision_seq: seq, text: body.text, changed_at_ms: Date.now() };
          fixture.away.changes.set(seq, change);
          value = { change };
        } else if (isUnservedRoute(url.href)) {
          await route.fulfill({ status: 404, body: "" });
          return;
        } else throw new Error(`Unexpected fixture API: ${method} ${url.pathname}`);
        await route.fulfill({ json: value });
        return;
      }
      const relative = url.pathname === "/" ? "index.html" : url.pathname.slice(1);
      const content = await readFile(path.join(root, relative)).catch(() => {
        const request = route.request();
        throw new Error(`The page asked for ${url.pathname}, which the build does not hold: a ${request.resourceType()} request from ${request.frame().url()}`);
      });
      await route.fulfill({
        body: content,
        contentType: relative.endsWith(".html")
          ? "text/html"
          : relative.endsWith(".js")
            ? "text/javascript"
            : relative.endsWith(".css")
              ? "text/css"
              : relative.endsWith(".webp")
                ? "image/webp"
                : relative.endsWith(".png")
                  ? "image/png"
                  : relative.endsWith(".jpg")
                    ? "image/jpeg"
                    : relative.endsWith(".svg")
                      ? "image/svg+xml"
                      : relative.endsWith(".woff2")
                        ? "font/woff2"
                        : "text/plain",
      });
    });
  }
  return fixture;
}
