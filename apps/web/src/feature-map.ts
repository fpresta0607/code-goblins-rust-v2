import type { Decision } from "./decision-queue";
import type { FirstRunStep } from "./shell/first-run-cards";
import type { TileContent } from "./shell/tile-layout";
import type { Theme } from "./theme";
import { WHATS_NEW, type IdeaId } from "./ui/help/help-content.ts";
import { notePages } from "./ui/help/release-note.ts";
import type { LauncherToolId } from "./ui/launcher";

export type Width = "desktop" | "phone";

export type FixtureState =
  | "first-run"
  | "first-run-new"
  | "first-run-machine"
  | "signing-in"
  | "ready"
  | "crew"
  | "steering"
  | "streaming"
  | "ceo-working"
  | "waiting-question"
  | "waiting-review"
  | "waiting-update"
  | "shipped"
  | "ceo-stopped"
  | "waiting-permission"
  | "waiting-approval"
  | "waiting-plan"
  | "reviewing-plan"
  | "reviewing-long-plan"
  | "quests"
  | "overlaps"
  | "merge-train"
  | "merge-train-away"
  | "merge-train-held"
  | "merge-train-updating"
  | "git-hosting"
  | "terminals"
  | "connectors"
  | "files"
  | "git"
  | "away-saving"
  | "away-unreadable"
  | "away-report"
  | "browsers"
  | "shows"
  | "artifacts"
  | "waiting-evidence"
  | "phone-not-set-up"
  | "phone-running"
  | "phone-not-running"
  | "decision-model"
  | "decision-model-unpriced"
  | "waiting-sign-in"
  | "waiting-key"
  | "waiting-spend"
  | "waiting-unreadable-card"
  | "waiting-elicitation"
  | "waiting-budget"
  | "new-version";

export type FeatureId =
  | "home"
  | "wall"
  | "wall-veiled"
  | "composer"
  | "away"
  | "away-saving"
  | "away-unreadable"
  | "away-report"
  | "away-report-again"
  | "away-change"
  | "ceo"
  | "working-line"
  | "message-foot"
  | "slash-menu"
  | "mention-menu"
  | "goblin-mentions"
  | "dictation"
  | "copied"
  | "send-now"
  | "shell-mode"
  | "attachments"
  | "command-center-button"
  | "alert"
  | "crew-faces"
  | "crew-sidebar"
  | "crew-sidebar-collapsed"
  | "sidebar-wordmark"
  | "sidebar-new-quest"
  | "sidebar-search"
  | "sidebar-command-center"
  | "sidebar-ceo"
  | "sidebar-goblin"
  | "sidebar-away"
  | "sidebar-settings"
  | "settings-notifications"
  | "settings-general"
  | "settings-agents"
  | "settings-more-agents"
  | "settings-search"
  | "settings-ceo"
  | "settings-keys"
  | "settings-variables"
  | "settings-connectors"
  | "settings-playbooks"
  | "settings-phone"
  | "settings-storage"
  | "settings-diagnostics"
  | "settings-about"
  | "empty-state"
  | "phone"
  | "phone-pairing"
  | "phone-not-set-up"
  | "phone-setup"
  | "phone-not-running"
  | "phone-unserved"
  | "settings-decision-model"
  | "settings-decision-model-unpriced"
  | "settings-decision-model-confirm"
  | "whats-new"
  | "whats-new-change"
  | "whats-new-next"
  | "whats-new-first-open"
  | TileContent["kind"]
  | "tile-swap"
  | "quest-project"
  | "quest-stage-map"
  | "quest-stage"
  | "quest-checks"
  | "quest-check-evidence"
  | "quest-rules"
  | "quest-assignment"
  | "quest-waiting"
  | "quest-joined"
  | "quest-held"
  | "quest-edits"
  | "quest-edits-incomplete"
  | "quest-reported"
  | "quest-overlaps"
  | "quest-overlap-decide"
  | "quest-overlap-overrule"
  | "quest-overlap-refused"
  | "quest-owner-decision"
  | "quest-route"
  | "quest-route-decision"
  | "quest-route-stage"
  | "merge-train"
  | "merge-train-possible-merge"
  | "merge-train-held"
  | "merge-train-updating"
  | "merge-train-remove"
  | "merge-train-removed"
  | "merge-train-refused"
  | "landing-card-waiting"
  | "landing-card-uncertain"
  | "landing-card-failed"
  | "terminal-screen"
  | "connection-detail"
  | "file-view"
  | "file-picture"
  | "file-search"
  | "launcher-file"
  | "stream-picture"
  | "drawing"
  | "component"
  | "stream-file"
  | "question-evidence"
  | "show"
  | "git-diff"
  | "git-new-file"
  | "git-history"
  | "git-delivery"
  | "git-pull-requests"
  | "git-merge-train"
  | "git-issues"
  | "pull-request-page"
  | "browser-page"
  | "browser-control"
  | "browser-refused"
  | "browser-closed"
  | "browser-stopped"
  | "browser-unserved"
  | "browser-address"
  | "browser-tabs"
  | "browser-own-tab"
  | "browser-menu"
  | "browser-sites"
  | "browser-site-open"
  | `launcher-${LauncherToolId}`
  | `${Exclude<Decision["kind"], "event">}-card`
  | "review-card"
  | "notice-update"
  | "notice-shipped"
  | "notice-stopped"
  | "plan-notes"
  | "plan-numbers"
  | "plan-picture"
  | "plan-questions"
  | "first-run"
  | `first-run-${FirstRunStep}`
  | "first-run-more"
  | "first-run-folder"
  | "first-run-browse"
  | "first-run-repositories"
  | "sign-in-terminal"
  | "sign-in-link"
  | "sign-in-methods"
  | "sign-in-refused"
  | "tour-offer"
  | "tour"
  | `tour-${IdeaId}`
  | "help-tour"
  | `help-idea-${IdeaId}`
  | "gallery";

type Press = { kind: "press"; role: "button" | "radio" | "menuitemradio"; name: string; isNamePrefix?: boolean; within?: FeatureId };

export type Step =
  | { kind: "open"; address: string }
  | Press
  | { kind: "type"; field: string; text: string; isSent?: boolean }
  | { kind: "attach"; field: string; file: string }
  | { kind: "drag"; tile: string; over: string }
  | { kind: "select"; text: string };

export type Reach = { desktop: readonly Step[]; phone?: readonly Step[] } | { desktop?: readonly Step[]; phone: readonly Step[] };

export type Feature = {
  name: string;
  mark: FeatureId;
  state: FixtureState | null;
  reach: Reach;
};

export type Visit<Id extends string> = { id: Id; width: Width; theme: Theme };

const press = (name: string, options: Omit<Press, "kind" | "role" | "name"> = {}): Press => ({ kind: "press", role: "button", name, ...options });
const everywhere = (steps: readonly Step[]): Reach => ({ desktop: steps, phone: steps });
const NEW_TILE = press("New tile");
const CONTINUE = press("Continue");
const searchFor = (text: string, result: Press): readonly Step[] => [NEW_TILE, { kind: "type", field: "Search", text }, result];
const ON_HOME = everywhere([]);
const ON_DESKTOP: Reach = { desktop: [] };
const OPEN_CARD_ON_DESKTOP = press("Command Center, 1 waiting", { within: "crew-sidebar" });
const OPEN_CARD_ON_PHONE = press("Command Center, 1 waiting");
const WAITING_CARD: Reach = { desktop: [OPEN_CARD_ON_DESKTOP], phone: [OPEN_CARD_ON_PHONE] };
const inWaitingCard = (step: Step): Reach => ({ desktop: [OPEN_CARD_ON_DESKTOP, step], phone: [OPEN_CARD_ON_PHONE, step] });
const NOTE_ON_A_STAGE: readonly Step[] = [
  press("Retry failed charges", { isNamePrefix: true, within: "plan-card" }),
  { kind: "type", field: "Add a note", text: "Run this stage first." },
  press("Add note", { within: "plan-card" }),
];
const OPEN_HELP = searchFor("help", press("Help", { isNamePrefix: true, within: "launcher" }));
const inSettings = (...steps: readonly Step[]): Reach => ({
  desktop: [press("Settings", { within: "crew-sidebar" }), ...steps],
  phone: [...searchFor("settings", press("Settings", { isNamePrefix: true, within: "launcher" })), ...steps],
});
const IN_HELP = everywhere(OPEN_HELP);
const section = (name: string): Press => press(name, { isNamePrefix: true, within: "settings" });
const inSection = (name: string, ...steps: readonly Step[]): Reach => inSettings(section(name), ...steps);
const OPEN_WHATS_NEW = press("What's new", { isNamePrefix: true, within: "settings" });
const NEXT_CHANGE = press("Next card", { within: "whats-new" });
const OPEN_PHONE = section("Phone");
const signInPress = (agent: string): Press => press(`Sign in ${agent}`, { within: "first-run-agents" });
const SIGN_IN_CODEX_THEN_LEAVE_ITS_TERMINAL_ON_PHONE: Reach = { desktop: [signInPress("Codex")], phone: [signInPress("Codex"), press("Back")] };
const FINISH_FIRST_RUN: readonly Step[] = [CONTINUE, { kind: "press", role: "radio", name: "Atlas", isNamePrefix: true }, CONTINUE, { kind: "press", role: "radio", name: "Claude Code" }, press("Start")];
const OPEN_QUESTS: readonly Step[] = [NEW_TILE, press("Quests", { within: "launcher" })];
const TYPE_TO_PIP: Step = { kind: "type", field: "Message Pip", text: "Also cover the expired case" };
const OPEN_QUEST: readonly Step[] = [...OPEN_QUESTS, press("Login timeout fix", { isNamePrefix: true, within: "quests" })];
const openQuest = (title: string): readonly Step[] => [...OPEN_QUESTS, press(title, { isNamePrefix: true, within: "quests" })];
const decideOverlap = (title: string, path: string, choice: string): Reach =>
  everywhere([...openQuest(title), { kind: "type", field: `Reason for ${path}`, text: "The sign-in form needs the session first" }, press(choice, { within: "quest-overlaps" })]);
const OPEN_TRAIN_ON_DESKTOP = press("Command Center, 4 waiting", { within: "crew-sidebar" });
const OPEN_TRAIN_ON_PHONE = press("Command Center, 4 waiting");
const inTrain = (...steps: readonly Step[]): Reach => ({ desktop: [OPEN_TRAIN_ON_DESKTOP, ...steps], phone: [OPEN_TRAIN_ON_PHONE, ...steps] });
const NEXT_LANDING = press("Next card", { within: "landing-card" });
const OPEN_TERMINAL: readonly Step[] = [NEW_TILE, press("Terminal", { within: "launcher" })];
const OPEN_CONNECTIONS: readonly Step[] = [NEW_TILE, press("Connections", { within: "launcher" })];
const OPEN_FILES: readonly Step[] = [NEW_TILE, press("Files", { within: "launcher" })];
const IN_ATLAS_FILES: readonly Step[] = [...OPEN_FILES, press("Atlas", { isNamePrefix: true, within: "files" })];
const OPEN_GIT: readonly Step[] = [NEW_TILE, press("Git", { within: "launcher" })];
const OPEN_CREW: readonly Step[] = [NEW_TILE, press("Goblin", { within: "launcher" })];
const gitSection = (name: string): readonly Step[] => [press("Section: Pull requests"), { kind: "press", role: "menuitemradio", name }];
const IN_QUEST_GIT: readonly Step[] = [...OPEN_GIT, ...gitSection("Changes"), press("Login timeout fix", { isNamePrefix: true, within: "git" })];
const OPEN_BROWSER: readonly Step[] = [NEW_TILE, press("Browser", { within: "launcher" })];
const browserOf = (project: string): readonly Step[] => [...OPEN_BROWSER, press(project, { isNamePrefix: true, within: "browser" })];
const IN_CONTROL: readonly Step[] = [...browserOf("Atlas"), press("Take control", { within: "browser" })];
const OPEN_TABS: readonly Step[] = [...browserOf("Atlas"), press("2 tabs", { within: "browser-address" })];
const IN_MY_TAB: readonly Step[] = [...OPEN_TABS, press("Vite app", { isNamePrefix: true, within: "browser-tabs" })];
const OPEN_CEO = { desktop: [press("CEO", { isNamePrefix: true, within: "crew-sidebar" })], phone: [press("CEO, conversation")] };
const tourCard = (...shown: readonly FeatureId[]): Reach =>
  everywhere([...OPEN_HELP, press("Start tour", { isNamePrefix: true, within: "help" }), ...shown.map((card) => press("Next", { within: card }))]);

export const FEATURES = {
  home: { name: "Home", mark: "home", state: "ready", reach: ON_HOME },
  wall: { name: "Wall", mark: "wall", state: "ready", reach: ON_HOME },
  "wall-veiled": { name: "Wall behind the work", mark: "wall", state: "ready", reach: OPEN_CEO },
  composer: { name: "Composer", mark: "composer", state: "ready", reach: ON_HOME },
  away: { name: "Away", mark: "home", state: "ready", reach: everywhere([press("Mode: Ask first. Shift Tab switches")]) },
  "away-saving": { name: "Away saving its report", mark: "home", state: "away-saving", reach: ON_HOME },
  "away-unreadable": { name: "Away unreadable", mark: "home", state: "away-unreadable", reach: ON_HOME },
  "away-report": { name: "Return report", mark: "away-report", state: "away-report", reach: ON_HOME },
  "away-change": { name: "Decision change", mark: "away-report", state: "away-report", reach: everywhere([press("Change: Which schema?", { within: "away-report" })]) },
  "away-report-again": {
    name: "Return report again",
    mark: "away-report",
    state: "away-report",
    reach: everywhere([press("Close", { within: "away-report" }), ...searchFor("away", press("Away report", { isNamePrefix: true, within: "launcher" }))]),
  },
  ceo: { name: "CEO", mark: "ceo", state: "streaming", reach: { desktop: [press("CEO", { isNamePrefix: true, within: "crew-sidebar" })], phone: [press("CEO, conversation")] } },
  "working-line": { name: "CEO at work", mark: "working-line", state: "ceo-working", reach: OPEN_CEO },
  "message-foot": { name: "Message foot", mark: "message-foot", state: "ready", reach: OPEN_CEO },
  "slash-menu": { name: "Skills and commands", mark: "slash-menu", state: "streaming", reach: everywhere([{ kind: "type", field: "Tell the CEO what to build", text: "/" }]) },
  "mention-menu": { name: "File mentions", mark: "mention-menu", state: "streaming", reach: everywhere([{ kind: "type", field: "Tell the CEO what to build", text: "Look at @" }]) },
  copied: {
    name: "Copy on select",
    mark: "copied",
    state: "crew",
    reach: {
      desktop: [press("Login tests", { isNamePrefix: true, within: "crew-sidebar" }), { kind: "select", text: "The refresh timer starts after the token has expired." }],
      phone: [press("Login tests", { isNamePrefix: true, within: "crew-faces" }), { kind: "select", text: "The refresh timer starts after the token has expired." }],
    },
  },
  dictation: {
    name: "Dictation",
    mark: "dictation",
    state: "crew",
    reach: {
      desktop: [press("Login tests", { isNamePrefix: true, within: "crew-sidebar" }), press("Dictate", { within: "goblin" })],
      phone: [press("Login tests", { isNamePrefix: true, within: "crew-faces" }), press("Dictate")],
    },
  },
  "goblin-mentions": { name: "Goblin mentions", mark: "goblin-mentions", state: "crew", reach: everywhere([{ kind: "type", field: "Tell the CEO what to build", text: "Ask @" }]) },
  "shell-mode": { name: "Shell command", mark: "shell-mode", state: "ready", reach: everywhere([{ kind: "type", field: "Tell the CEO what to build", text: "!cargo test" }]) },
  attachments: { name: "Attached files", mark: "attachments", state: "ready", reach: everywhere([{ kind: "attach", field: "Tell the CEO what to build", file: "notes.md" }]) },
  "send-now": {
    name: "Send now",
    mark: "send-now",
    state: "steering",
    reach: {
      desktop: [press("Login tests", { isNamePrefix: true, within: "crew-sidebar" }), TYPE_TO_PIP],
      phone: [press("Login tests", { isNamePrefix: true, within: "crew-faces" }), TYPE_TO_PIP],
    },
  },
  "command-center-button": { name: "Command Center button", mark: "command-center-button", state: "waiting-question", reach: { phone: [] } },
  alert: { name: "Alert", mark: "alert", state: "waiting-question", reach: ON_DESKTOP },
  "crew-faces": { name: "Crew faces", mark: "crew-faces", state: "crew", reach: { phone: [] } },
  "crew-sidebar": { name: "Crew sidebar", mark: "crew-sidebar", state: "crew", reach: ON_DESKTOP },
  "crew-sidebar-collapsed": { name: "Collapsed sidebar", mark: "crew-sidebar", state: "crew", reach: { desktop: [press("Collapse sidebar")] } },
  "sidebar-wordmark": { name: "Wordmark", mark: "sidebar-wordmark", state: "ready", reach: ON_DESKTOP },
  "sidebar-new-quest": { name: "New quest", mark: "sidebar-new-quest", state: "ready", reach: ON_DESKTOP },
  "sidebar-search": { name: "Search", mark: "sidebar-search", state: "ready", reach: ON_DESKTOP },
  "sidebar-command-center": { name: "Command Center entry", mark: "sidebar-command-center", state: "ready", reach: ON_DESKTOP },
  "sidebar-ceo": { name: "CEO row", mark: "sidebar-ceo", state: "ready", reach: ON_DESKTOP },
  "sidebar-goblin": { name: "Goblin row", mark: "sidebar-goblin", state: "crew", reach: ON_DESKTOP },
  "sidebar-away": { name: "Away row", mark: "sidebar-away", state: "ready", reach: ON_DESKTOP },
  "sidebar-settings": { name: "Settings row", mark: "sidebar-settings", state: "ready", reach: ON_DESKTOP },
  goblin: {
    name: "Goblin tile",
    mark: "goblin",
    state: "crew",
    reach: { desktop: [press("Login tests", { isNamePrefix: true, within: "crew-sidebar" })], phone: [press("Login tests", { isNamePrefix: true, within: "crew-faces" })] },
  },
  "tile-swap": {
    name: "Tile swap",
    mark: "tile-swap",
    state: "crew",
    reach: {
      desktop: [press("Login tests", { isNamePrefix: true, within: "crew-sidebar" }), NEW_TILE, press("Command Center", { within: "launcher" }), { kind: "drag", tile: "Command Center", over: "Login tests" }],
    },
  },
  "command-center": { name: "Command Center", mark: "command-center", state: "ready", reach: { desktop: [press("Command Center", { within: "crew-sidebar" })], phone: [press("Command Center")] } },
  settings: { name: "Settings", mark: "settings", state: "ready", reach: inSettings() },
  "settings-notifications": { name: "Notifications row", mark: "settings-notifications", state: "ready", reach: inSection("Alerts") },
  "settings-general": { name: "General settings", mark: "settings-general", state: "ready", reach: inSection("General") },
  "settings-agents": { name: "Agents settings", mark: "settings-agents", state: "signing-in", reach: inSection("Agents") },
  "settings-more-agents": { name: "More agents settings",mark: "settings-agents", state: "signing-in", reach: inSection("Agents", press("More agents", { within: "settings-agents" })) },
  "settings-search": { name: "Settings search", mark: "settings", state: "ready", reach: inSettings({ kind: "type", field: "Search settings", text: "theme" }) },
  "settings-ceo": { name: "CEO settings", mark: "settings-ceo", state: "ready", reach: inSection("CEO") },
  "settings-keys": { name: "Keys", mark: "settings-keys", state: "ready", reach: inSection("Keys") },
  "settings-variables": { name: "Variables", mark: "settings-variables", state: "ready", reach: inSection("Variables") },
  "settings-connectors": { name: "Connectors settings", mark: "settings-connectors", state: "ready", reach: inSection("Connectors") },
  "settings-playbooks": { name: "Playbooks", mark: "settings-playbooks", state: "ready", reach: inSection("Playbooks") },
  "settings-phone": { name: "Phone section", mark: "settings-phone", state: "phone-running", reach: inSection("Phone") },
  "settings-storage": { name: "Storage settings", mark: "settings-storage", state: "ready", reach: inSection("Storage") },
  "settings-diagnostics": { name: "Diagnostics", mark: "settings-diagnostics", state: "ready", reach: inSection("Diagnostics") },
  "settings-about": { name: "About", mark: "settings-about", state: "ready", reach: inSection("About") },
  "empty-state": { name: "Empty panel", mark: "empty-state", state: "ready", reach: everywhere(OPEN_CREW) },
  phone: { name: "Phone", mark: "phone", state: "phone-running", reach: inSettings(OPEN_PHONE) },
  "phone-pairing": { name: "Pairing code", mark: "phone-pairing", state: "phone-running", reach: inSettings(OPEN_PHONE, press("Pair phone", { within: "phone" })) },
  "phone-not-set-up": { name: "Phone not set up", mark: "phone", state: "phone-not-set-up", reach: inSettings(OPEN_PHONE) },
  "phone-setup": { name: "Phone address", mark: "phone-setup", state: "phone-not-set-up", reach: inSettings(OPEN_PHONE, press("Set up", { within: "phone" })) },
  "phone-not-running": { name: "Phone not running", mark: "phone", state: "phone-not-running", reach: inSettings(OPEN_PHONE) },
  "phone-unserved": { name: "Phone not served", mark: "phone", state: "ready", reach: inSettings(OPEN_PHONE) },
  "settings-decision-model": { name: "Decision model", mark: "settings-decision-model", state: "decision-model", reach: inSection("Decision model") },
  "settings-decision-model-unpriced": { name: "Unpriced decision model", mark: "settings-decision-model", state: "decision-model-unpriced", reach: inSection("Decision model") },
  "settings-decision-model-confirm": {
    name: "Briefs confirmation",
    mark: "settings-decision-model-confirm",
    state: "decision-model-unpriced",
    reach: inSection("Decision model", press("Turn on decision model", { within: "settings" })),
  },
  "whats-new": { name: "What's New", mark: "whats-new", state: "ready", reach: inSection("About", OPEN_WHATS_NEW) },
  "whats-new-change": { name: "What's New next change", mark: "whats-new", state: "ready", reach: inSection("About", OPEN_WHATS_NEW, NEXT_CHANGE) },
  "whats-new-next": {
    name: "What's New coming next",
    mark: "whats-new",
    state: "ready",
    reach: inSection("About", OPEN_WHATS_NEW, ...Array.from({ length: notePages(WHATS_NEW[0]) - 1 }, () => NEXT_CHANGE)),
  },
  "whats-new-first-open": { name: "What's New on a new version", mark: "whats-new", state: "new-version", reach: ON_HOME },
  help: { name: "Help", mark: "help", state: "ready", reach: IN_HELP },
  usage: { name: "Usage", mark: "usage", state: "ready", reach: everywhere(searchFor("context", press("Usage This month, context", { within: "launcher" }))) },
  quests: { name: "Quests", mark: "quests", state: "quests", reach: everywhere(searchFor("quests", press("Quests Stages, checks, rules", { within: "launcher" }))) },
  "quest-project": { name: "Project group", mark: "quest-project", state: "quests", reach: everywhere(OPEN_QUESTS) },
  "quest-stage-map": { name: "Stage map", mark: "quest-stage-map", state: "quests", reach: everywhere(OPEN_QUEST) },
  "quest-stage": {
    name: "Stage",
    mark: "quest-stage",
    state: "quests",
    reach: everywhere([...OPEN_QUEST, press("Build", { isNamePrefix: true, within: "quest-stage-map" })]),
  },
  "quest-checks": { name: "Checks timeline", mark: "quest-checks", state: "quests", reach: everywhere(OPEN_QUEST) },
  "quest-check-evidence": {
    name: "Check evidence",
    mark: "quest-check-evidence",
    state: "quests",
    reach: everywhere([...OPEN_QUEST, press("Build", { isNamePrefix: true, within: "quest-stage-map" }), press("Unit tests", { isNamePrefix: true, within: "quest-stage-map" })]),
  },
  "quest-rules": { name: "Rules", mark: "quest-rules", state: "quests", reach: everywhere(OPEN_QUESTS) },
  "quest-assignment": { name: "CEO's choice", mark: "quest-assignment", state: "overlaps", reach: everywhere(OPEN_QUEST) },
  "quest-waiting": { name: "Queued and waiting", mark: "quest-waiting", state: "overlaps", reach: everywhere(openQuest("Session expiry banner")) },
  "quest-joined": { name: "Joined quest", mark: "quest-assignment", state: "overlaps", reach: everywhere(openQuest("Cover the expired case")) },
  "quest-held": { name: "Held quest", mark: "quest-held", state: "overlaps", reach: everywhere(OPEN_QUESTS) },
  "quest-edits": { name: "Changes", mark: "quest-edits", state: "overlaps", reach: everywhere(OPEN_QUEST) },
  "quest-edits-incomplete": { name: "Incomplete changes", mark: "quest-edits-incomplete", state: "overlaps", reach: everywhere(openQuest("Remember me")) },
  "quest-reported": { name: "Reported changes", mark: "quest-reported", state: "overlaps", reach: everywhere(OPEN_QUEST) },
  "quest-overlaps": { name: "Overlaps", mark: "quest-overlaps", state: "overlaps", reach: everywhere(OPEN_QUEST) },
  "quest-overlap-decide": { name: "Owner's decision", mark: "quest-owner-decision", state: "overlaps", reach: decideOverlap("Remember me", "src/auth/session.rs", "Login timeout fix continues") },
  "quest-overlap-overrule": {
    name: "Overruling the CEO",
    mark: "quest-owner-decision",
    state: "overlaps",
    reach: decideOverlap("Remember me", "src/auth/refresh.rs", "Remember me continues instead"),
  },
  "quest-overlap-refused": { name: "Refused decision", mark: "quest-overlap-refused", state: "overlaps", reach: decideOverlap("Token cleanup", "src/auth/schema.rs", "Token cleanup continues") },
  "quest-owner-decision": { name: "Owner decided", mark: "quest-owner-decision", state: "overlaps", reach: everywhere(openQuest("Token cleanup")) },
  "quest-route": { name: "Route", mark: "quest-route", state: "decision-model", reach: everywhere(OPEN_QUEST) },
  "quest-route-stage": { name: "Stage route", mark: "quest-route-stage", state: "decision-model", reach: everywhere([...OPEN_QUEST, press("Plan", { isNamePrefix: true, within: "quest-route" })]) },
  "quest-route-decision": { name: "Route not asked", mark: "quest-route-decision", state: "decision-model", reach: everywhere(openQuest("Remember me")) },
  "merge-train": { name: "Merge train", mark: "merge-train", state: "merge-train", reach: inTrain() },
  "merge-train-possible-merge": { name: "Possibly merged removal", mark: "merge-train-possible-merge", state: "merge-train", reach: inTrain() },
  "merge-train-held": { name: "Held train", mark: "merge-train-held", state: "merge-train-held", reach: inTrain() },
  "merge-train-updating": {
    name: "Updating entry",
    mark: "merge-train",
    state: "merge-train-updating",
    reach: { desktop: [press("Command Center", { within: "crew-sidebar" })], phone: [press("Command Center")] },
  },
  "merge-train-remove": { name: "Removing from the train", mark: "merge-train", state: "merge-train", reach: inTrain(press("Remove Docs update", { within: "merge-train" })) },
  "merge-train-removed": {
    name: "Removal that may have merged",
    mark: "merge-train-possible-merge",
    state: "merge-train",
    reach: inTrain(press("Remove Search ranking", { within: "merge-train" }), press("Remove Search ranking", { within: "merge-train" })),
  },
  "merge-train-refused": {
    name: "Refused removal",
    mark: "merge-train-refused",
    state: "merge-train-away",
    reach: {
      desktop: [press("Command Center", { within: "crew-sidebar" }), press("Remove Docs update", { within: "merge-train" }), press("Remove Docs update", { within: "merge-train" })],
      phone: [press("Command Center"), press("Remove Docs update", { within: "merge-train" }), press("Remove Docs update", { within: "merge-train" })],
    },
  },
  "landing-card": { name: "Landing card", mark: "landing-card", state: "merge-train", reach: inTrain() },
  "landing-card-waiting": { name: "Landing waiting for you", mark: "landing-card", state: "merge-train", reach: inTrain(NEXT_LANDING) },
  "landing-card-uncertain": { name: "Uncertain landing", mark: "landing-card", state: "merge-train", reach: inTrain(NEXT_LANDING, NEXT_LANDING) },
  "landing-card-failed": { name: "Failed landing", mark: "landing-card", state: "merge-train", reach: inTrain(NEXT_LANDING, NEXT_LANDING, NEXT_LANDING) },
  terminal: { name: "Terminal", mark: "terminal", state: "terminals", reach: everywhere(OPEN_TERMINAL) },
  "terminal-screen": { name: "Live terminal", mark: "terminal-screen", state: "terminals", reach: everywhere([...OPEN_TERMINAL, press("Atlas running", { within: "terminal" })]) },
  connections: { name: "Connections", mark: "connections", state: "connectors", reach: everywhere(OPEN_CONNECTIONS) },
  "connection-detail": { name: "Connector detail", mark: "connection-detail", state: "connectors", reach: everywhere([...OPEN_CONNECTIONS, press("GitHub", { isNamePrefix: true, within: "connections" })]) },
  files: { name: "Files", mark: "files", state: "files", reach: everywhere(IN_ATLAS_FILES) },
  "file-view": { name: "Open file", mark: "file-view", state: "files", reach: everywhere([...IN_ATLAS_FILES, press("README.md", { within: "files" })]) },
  "file-picture": {
    name: "Open picture",
    mark: "file-view",
    state: "files",
    reach: everywhere([...IN_ATLAS_FILES, press("docs", { isNamePrefix: true, within: "files" }), press("diagram.png", { within: "files" })]),
  },
  "file-search": { name: "File search", mark: "files", state: "files", reach: everywhere([...IN_ATLAS_FILES, { kind: "type", field: "Search files", text: "session" }]) },
  "launcher-file": { name: "File from search", mark: "file-view", state: "files", reach: everywhere(searchFor("session", press("session.rs", { isNamePrefix: true, within: "launcher" }))) },
  "stream-picture": { name: "Picture in the stream", mark: "stream-picture", state: "files", reach: OPEN_CEO },
  artifact: {
    name: "Artifact tile",
    mark: "artifact",
    state: "artifacts",
    reach: { desktop: [...OPEN_CEO.desktop, press("Open Suite times")], phone: [...OPEN_CEO.phone, press("Open Suite times")] },
  },
  drawing: { name: "Drawing in the stream", mark: "drawing", state: "artifacts", reach: OPEN_CEO },
  component: { name: "Component in the stream", mark: "component", state: "artifacts", reach: OPEN_CEO },
  "stream-file": { name: "File in the stream", mark: "stream-file", state: "artifacts", reach: OPEN_CEO },
  "question-evidence": { name: "Question with evidence", mark: "component", state: "waiting-evidence", reach: WAITING_CARD },
  show: { name: "Show", mark: "show", state: "shows", reach: OPEN_CEO },
  git: { name: "Git", mark: "git", state: "git", reach: everywhere(IN_QUEST_GIT) },
  "git-diff": { name: "Diff", mark: "git-diff", state: "git", reach: everywhere([...IN_QUEST_GIT, press("session.rs", { isNamePrefix: true, within: "git" })]) },
  "git-new-file": { name: "New file diff", mark: "git-diff", state: "git", reach: everywhere([...IN_QUEST_GIT, press("refresh.rs", { isNamePrefix: true, within: "git" })]) },
  "git-history": { name: "History", mark: "git-history", state: "git", reach: everywhere(IN_QUEST_GIT) },
  "git-delivery": { name: "Commit", mark: "git-delivery", state: "git", reach: everywhere(IN_QUEST_GIT) },
  "git-pull-requests": { name: "Pull requests", mark: "git-pull-requests", state: "git-hosting", reach: everywhere(OPEN_GIT) },
  "pull-request-page": {
    name: "Pull request page",
    mark: "pull-request-page",
    state: "git-hosting",
    reach: everywhere([...OPEN_GIT, press("Stream the export", { isNamePrefix: true, within: "git-pull-requests" })]),
  },
  "git-merge-train": { name: "Merge train section", mark: "merge-train", state: "git-hosting", reach: everywhere([...OPEN_GIT, ...gitSection("Merge train")]) },
  "git-issues": { name: "Issues", mark: "git-issues", state: "git-hosting", reach: everywhere([...OPEN_GIT, ...gitSection("Issues")]) },
  browser: { name: "Browser", mark: "browser", state: "browsers", reach: everywhere(OPEN_BROWSER) },
  "browser-page": { name: "Live page", mark: "browser-page", state: "browsers", reach: everywhere(browserOf("Atlas")) },
  "browser-control": { name: "Browser control", mark: "browser-control", state: "browsers", reach: { desktop: IN_CONTROL } },
  "browser-refused": {
    name: "Refused address",
    mark: "browser-control",
    state: "browsers",
    reach: { desktop: [...IN_CONTROL, { kind: "type", field: "Address", text: "file:///etc/hosts", isSent: true }] },
  },
  "browser-closed": { name: "Closed browser", mark: "browser", state: "browsers", reach: everywhere(browserOf("Shop")) },
  "browser-stopped": { name: "No browser running", mark: "browser", state: "browsers", reach: everywhere(browserOf("Studio")) },
  "browser-unserved": { name: "Browser not served", mark: "browser", state: "ready", reach: everywhere(browserOf("Atlas")) },
  "browser-address": { name: "Address line", mark: "browser-address", state: "browsers", reach: everywhere(browserOf("Atlas")) },
  "browser-tabs": { name: "Tab list", mark: "browser-tabs", state: "browsers", reach: everywhere(OPEN_TABS) },
  "browser-own-tab": { name: "Your tab", mark: "browser-address", state: "browsers", reach: everywhere(IN_MY_TAB) },
  "browser-menu": { name: "Back and forward", mark: "browser-address", state: "browsers", reach: { phone: [...IN_MY_TAB, press("Back and forward", { within: "browser-address" })] } },
  "browser-sites": { name: "Site cards", mark: "browser-sites", state: "browsers", reach: everywhere(OPEN_BROWSER) },
  "browser-site-open": { name: "Opened site", mark: "browser-address", state: "browsers", reach: everywhere([...OPEN_BROWSER, press("Maple Lane Bakery", { isNamePrefix: true, within: "browser-sites" })]) },
  launcher: { name: "Launcher", mark: "launcher", state: "ready", reach: everywhere([NEW_TILE]) },
  "launcher-goblin": { name: "Goblin tool", mark: "crew", state: "shows", reach: everywhere(OPEN_CREW) },
  crew: { name: "Crew tile", mark: "crew", state: "shows", reach: everywhere(OPEN_CREW) },
  "launcher-command-center": { name: "Command Center tool", mark: "command-center", state: "ready", reach: everywhere([NEW_TILE, press("Command Center", { within: "launcher" })]) },
  "launcher-usage": { name: "Usage tool", mark: "usage", state: "ready", reach: everywhere([NEW_TILE, press("Usage", { within: "launcher" })]) },
  "launcher-quests": { name: "Quests tool", mark: "quests", state: "quests", reach: everywhere(OPEN_QUESTS) },
  "launcher-terminal": { name: "Terminal tool", mark: "terminal", state: "ready", reach: everywhere(OPEN_TERMINAL) },
  "launcher-connections": { name: "Connections tool", mark: "connections", state: "ready", reach: everywhere(OPEN_CONNECTIONS) },
  "launcher-files": { name: "Files tool", mark: "files", state: "ready", reach: everywhere(OPEN_FILES) },
  "launcher-git": { name: "Git tool", mark: "git", state: "ready", reach: everywhere(OPEN_GIT) },
  "launcher-browser": { name: "Browser tool", mark: "browser", state: "ready", reach: everywhere(OPEN_BROWSER) },
  "review-card": { name: "Merge review", mark: "review-card", state: "waiting-review", reach: WAITING_CARD },
  "notice-update": { name: "Update ready", mark: "notice-update", state: "waiting-update", reach: WAITING_CARD },
  "notice-shipped": { name: "Quest shipped", mark: "notice-shipped", state: "shipped", reach: WAITING_CARD },
  "notice-stopped": { name: "CEO stopped", mark: "notice-stopped", state: "ceo-stopped", reach: WAITING_CARD },
  "question-card": { name: "Question card", mark: "question-card", state: "waiting-question", reach: WAITING_CARD },
  "permission-card": { name: "Run card", mark: "permission-card", state: "waiting-permission", reach: WAITING_CARD },
  "approval-card": { name: "Connector run card", mark: "approval-card", state: "waiting-approval", reach: WAITING_CARD },
  "decision-model-card": { name: "Decision model card", mark: "decision-model-card", state: "decision-model", reach: WAITING_CARD },
  "sign-in-card": { name: "Sign-in card", mark: "sign-in-card", state: "waiting-sign-in", reach: WAITING_CARD },
  "key-card": { name: "Key card", mark: "key-card", state: "waiting-key", reach: WAITING_CARD },
  "spend-card": { name: "Spend card", mark: "spend-card", state: "waiting-spend", reach: WAITING_CARD },
  "budget-card": { name: "Repairs used up card", mark: "budget-card", state: "waiting-budget", reach: WAITING_CARD },
  "elicitation-card": { name: "Question from an agent", mark: "elicitation-card", state: "waiting-elicitation", reach: WAITING_CARD },
  "unreadable-card": { name: "Card that cannot be shown", mark: "unreadable-card", state: "waiting-unreadable-card", reach: WAITING_CARD },
  "plan-card": { name: "Plan review", mark: "plan-card", state: "waiting-plan", reach: WAITING_CARD },
  "plan-notes": { name: "Note on a stage", mark: "plan-notes", state: "reviewing-plan", reach: inWaitingCard(press("Retry failed charges", { isNamePrefix: true, within: "plan-card" })) },
  "plan-numbers": { name: "Numbered notes", mark: "plan-notes", state: "reviewing-plan", reach: { desktop: [OPEN_CARD_ON_DESKTOP, ...NOTE_ON_A_STAGE], phone: [OPEN_CARD_ON_PHONE, ...NOTE_ON_A_STAGE] } },
  "plan-picture": { name: "Point on a picture", mark: "plan-picture", state: "reviewing-plan", reach: inWaitingCard(press("Point on App icon", { within: "plan-card" })) },
  "plan-questions": {
    name: "Long plan with questions",
    mark: "plan-questions",
    state: "reviewing-long-plan",
    reach: { desktop: [OPEN_CARD_ON_DESKTOP, press("Maximize", { within: "command-center" })], phone: [OPEN_CARD_ON_PHONE] },
  },
  "first-run": { name: "First run", mark: "home", state: "first-run", reach: ON_HOME },
  "first-run-machine": { name: "This computer", mark: "first-run-machine", state: "first-run-machine", reach: ON_HOME },
  "first-run-agents": { name: "Your agents", mark: "first-run-agents", state: "first-run", reach: ON_HOME },
  "first-run-more": { name: "More agents", mark: "first-run-more", state: "first-run", reach: everywhere([press("More agents", { isNamePrefix: true })]) },
  "first-run-projects": { name: "Your projects", mark: "first-run-projects", state: "first-run", reach: everywhere([CONTINUE]) },
  "first-run-folder": { name: "Projects folder", mark: "first-run-folder", state: "first-run-new", reach: everywhere([CONTINUE]) },
  "first-run-browse": { name: "Folder browser", mark: "first-run-browse", state: "first-run-new", reach: everywhere([CONTINUE, press("Choose another")]) },
  "first-run-repositories": { name: "Repositories", mark: "first-run-repositories", state: "first-run-new", reach: everywhere([CONTINUE, press("Yes")]) },
  "first-run-ceo": {
    name: "Who runs your CEO",
    mark: "first-run-ceo",
    state: "first-run",
    reach: everywhere([CONTINUE, { kind: "press", role: "radio", name: "Atlas", isNamePrefix: true }, CONTINUE]),
  },
  "sign-in-terminal": { name: "Sign-in in a terminal", mark: "sign-in-terminal", state: "signing-in", reach: SIGN_IN_CODEX_THEN_LEAVE_ITS_TERMINAL_ON_PHONE },
  "sign-in-link": { name: "Sign-in link", mark: "sign-in-link", state: "signing-in", reach: SIGN_IN_CODEX_THEN_LEAVE_ITS_TERMINAL_ON_PHONE },
  "sign-in-methods": { name: "Sign-in methods", mark: "sign-in-methods", state: "signing-in", reach: everywhere([signInPress("Gemini CLI")]) },
  "sign-in-refused": { name: "Sign-in refused", mark: "sign-in-refused", state: "signing-in", reach: everywhere([signInPress("Pi")]) },
  "tour-offer": { name: "Tour offer", mark: "tour-offer", state: "first-run", reach: everywhere(FINISH_FIRST_RUN) },
  tour: { name: "Tour", mark: "tour-ceo", state: "first-run", reach: everywhere([...FINISH_FIRST_RUN, press("Start tour", { within: "tour-offer" })]) },
  "tour-ceo": { name: "The CEO card", mark: "tour-ceo", state: "ready", reach: tourCard() },
  "tour-quest": { name: "Quests card", mark: "tour-quest", state: "ready", reach: tourCard("tour-ceo") },
  "tour-goblin": { name: "Goblins card", mark: "tour-goblin", state: "ready", reach: tourCard("tour-ceo", "tour-quest") },
  "tour-command-center": { name: "Command Center card", mark: "tour-command-center", state: "ready", reach: tourCard("tour-ceo", "tour-quest", "tour-goblin") },
  "tour-away": { name: "Away card", mark: "tour-away", state: "ready", reach: tourCard("tour-ceo", "tour-quest", "tour-goblin", "tour-command-center") },
  "help-tour": { name: "Start tour", mark: "help-tour", state: "ready", reach: IN_HELP },
  "help-idea-ceo": { name: "The CEO idea", mark: "help-idea-ceo", state: "ready", reach: IN_HELP },
  "help-idea-quest": { name: "Quests idea", mark: "help-idea-quest", state: "ready", reach: IN_HELP },
  "help-idea-goblin": { name: "Goblins idea", mark: "help-idea-goblin", state: "ready", reach: IN_HELP },
  "help-idea-command-center": { name: "Command Center idea", mark: "help-idea-command-center", state: "ready", reach: IN_HELP },
  "help-idea-away": { name: "Away idea", mark: "help-idea-away", state: "ready", reach: IN_HELP },
  gallery: { name: "Gallery", mark: "gallery", state: null, reach: everywhere([{ kind: "open", address: "#gallery" }]) },
} as const satisfies Readonly<Record<FeatureId, Feature>>;

export type FeatureMark = (typeof FEATURES)[FeatureId]["mark"];

declare module "react" {
  interface HTMLAttributes<T> {
    "data-feature"?: FeatureMark;
  }
}

export const WIDTHS: readonly Width[] = ["desktop", "phone"];
export const THEMES: readonly Theme[] = ["night", "light"];

export function isFeatureId(value: string): value is FeatureId {
  return Object.hasOwn(FEATURES, value);
}

export function featureIds(): FeatureId[] {
  return Object.keys(FEATURES).filter(isFeatureId);
}

export function featureVisits<Id extends string>(features: Readonly<Record<Id, { reach: Reach }>>): Visit<Id>[] {
  const visits: Visit<Id>[] = [];
  for (const id in features) {
    for (const width of WIDTHS.filter((candidate) => features[id].reach[candidate] !== undefined)) {
      visits.push(...THEMES.map((theme) => ({ id, width, theme })));
    }
  }
  return visits;
}
