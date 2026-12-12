import type { IconName } from "../../Icon";

export type HelpStartId = "quest" | "card" | "away" | "tile";
export type HelpStart = { id: HelpStartId; icon: IconName; name: string; detail: string };
export type HelpKey = { keys: readonly string[]; label: string };
export type Idea = { id: string; icon: IconName; name: string; detail: string; text: string; press: string };
export type ReleaseChange = { title: string; line: string };
export type ReleaseNote = { version: string; date: string; changes: readonly ReleaseChange[]; next: readonly string[] };

export const IDEAS = [
  {
    id: "ceo",
    icon: "crown",
    name: "The CEO",
    detail: "you talk to one CEO",
    text: "You talk to one CEO. Say what you want, and it decides who does the work.",
    press: "Open CEO",
  },
  {
    id: "quest",
    icon: "task",
    name: "Quests",
    detail: "work, checked before it lands",
    text: "A quest is one piece of work, and it is checked before it lands. Open a quest to see what passed.",
    press: "Open quests",
  },
  {
    id: "goblin",
    icon: "watch",
    name: "Goblins",
    detail: "one agent at work each",
    text: "Each goblin is one agent at work. Open one to watch its session.",
    press: "Find goblins",
  },
  {
    id: "command-center",
    icon: "inbox",
    name: "Command Center",
    detail: "what needs you, one card each",
    text: "When something needs you, it waits in the Command Center as one card.",
    press: "Open cards",
  },
  {
    id: "away",
    icon: "moon",
    name: "Away",
    detail: "the CEO decides while you are out",
    text: "Turn on Away when you step out, and the CEO decides what it may without asking you. When you turn it off, its report lists each decision, and you can change any of them.",
    press: "Turn on",
  },
] as const satisfies readonly Idea[];

export type IdeaId = (typeof IDEAS)[number]["id"];

export const AGENT_SETUP = "Install adds the agent adapter Goblins needs, even if you already have the command-line tool. On Windows, Goblins installs and runs the adapter in Ubuntu.";

export const TOUR = {
  title: "A short tour",
  text: "The tour shows five ideas, one card each. Help can start it later.",
  start: "Start tour",
  decline: "Not now",
  leave: "End tour",
  next: "Next",
  done: "Done",
  awayOn: "Away is on",
  detail: "five cards from the CEO",
} as const;

/** The four ways to start. */
export const HELP_STARTS: readonly HelpStart[] = [
  { id: "quest", icon: "send", name: "Give the CEO a quest", detail: "say what you want built" },
  { id: "card", icon: "inbox", name: "Answer a card", detail: "the green button means one is waiting" },
  { id: "away", icon: "moon", name: "Go away", detail: "the CEO decides and reports back" },
  { id: "tile", icon: "plus", name: "Open a tile", detail: "terminal, browser, files, Git" },
];

/** The keys worth knowing. */
export const HELP_KEYS: readonly HelpKey[] = [
  { keys: ["Ctrl", "K"], label: "Open anything" },
  { keys: ["Alt", "Shift", "Arrows"], label: "Swap tiles" },
  { keys: ["Shift", "Tab"], label: "Ask first or Away" },
  { keys: ["Enter"], label: "Send" },
  { keys: ["Ctrl", "Enter"], label: "Send now" },
  { keys: ["Esc"], label: "Stop a goblin" },
  { keys: ["Ctrl", "C"], label: "Interrupt a goblin" },
  { keys: ["Up"], label: "Earlier messages" },
  { keys: ["@"], label: "Mention goblins or files" },
  { keys: ["!"], label: "Run a command" },
  { keys: ["Ctrl", "Shift", "Space"], label: "Hold to dictate" },
  { keys: ["Ctrl", "+"], label: "Larger text" },
  { keys: ["Ctrl", "-"], label: "Smaller text" },
  { keys: ["F8"], label: "Leave a page you drive" },
];

export const WHATS_NEW: readonly ReleaseNote[] = [
  {
    version: "2.0.0-3",
    date: "2026-12-12",
    changes: [
      { title: "Your projects on first run", line: "Setup finds your projects folder and lets you pick the repositories to add." },
      { title: "Files in messages", line: "Drop a folder into a chat to attach its files, or paste a picture." },
      { title: "Messages waiting to go", line: "Edit a queued message, send it next or cancel it before the goblin reads it." },
      { title: "Answers you can correct", line: "Dictate an answer or attach a file, then send a correction from your answer history." },
      { title: "One square per goblin", line: "The crew shows each goblin on a quest, and its square opens its own chat." },
      { title: "A closer look", line: "Open a chart, table, diagram or picture from a chat in a tile of its own." },
      { title: "Review in Git", line: "Read changes side by side and send the CEO a note on several lines at once." },
      { title: "Local sites", line: "The Browser tile previews a running site and reloads it as a goblin makes changes." },
      { title: "Connectors from the registry", line: "Preview a connector in Connections before you add it to a project." },
      { title: "Backups and old chats", line: "Open Storage in Settings to back up your work or read an archived chat." },
      { title: "Drafts kept for you", line: "The engine saves your drafts, attachments and tile layout for when you come back." },
      { title: "Desktop updates", line: "Update Code Goblins checks the new build's signature and keeps the previous build." },
    ],
    next: ["Checking tiers", "Pinned browser per project", "Connector sign-in", "Permission modes", "Usage limits", "Sign-in from another machine", "Live agent qualification"],
  },
  {
    version: "2.0.0-2",
    date: "2026-12-10",
    changes: [
      { title: "Plans you can send back", line: "Your notes and answers go back to the CEO, which proposes the plan again." },
      { title: "The merge train", line: "Verified work lands in order, and the Command Center shows what it waits for." },
      { title: "Landing cards", line: "High-risk work that passed its checks waits for your approval before it merges." },
      { title: "The decision model", line: "Settings can let a small model sort new work, with a daily cap and a price ceiling." },
      { title: "A quest's route", line: "A quest shows its kind of work and which agent and model each stage got." },
      { title: "Context for each stage", line: "Every stage starts with the notes and code that fit it, kept on record." },
      { title: "Edits and notes in Git", line: "The Git tile saves a small edit and keeps your notes on a line of a diff." },
      { title: "A project's history", line: "The Git tile lists a project's commits and opens each one's changes." },
      { title: "Plan limits in Usage", line: "Usage shows when a plan is at its limit and when it resets, as its provider says." },
      { title: "A goblin's own screen", line: "A goblin can open and use an application on a screen of its own, never on yours." },
      { title: "New release note", line: "The first launch of a new version shows what changed, once." },
    ],
    next: ["Live agent qualification", "Cards that run a command", "Files in messages", "Backup and restore", "Storage limits", "The phone's new pairing", "The macOS sandbox"],
  },
  {
    version: "2.0.0-1",
    date: "2026-12-09",
    changes: [
      { title: "First run", line: "Three cards on Home set up your agents, a project and who runs your CEO." },
      { title: "The CEO conversation", line: "You talk to one CEO, which streams its answers and queues what you send." },
      { title: "Plan review", line: "A plan the CEO proposes waits in the Command Center for your approval." },
      { title: "Quests tile", line: "Every quest is listed under its project with what it waits for." },
      { title: "Stage map and checks", line: "A quest's stages form a map, and each check opens to its evidence." },
      { title: "One card at a time", line: "Questions, permission requests, connector calls and plans wait as cards." },
      { title: "Count and notifications", line: "The window title counts waiting cards, and Settings can turn on notifications." },
      { title: "Launcher and tiles", line: "Ctrl K opens the launcher, and tiles split, resize, maximize and swap." },
      { title: "Goblins and the crew", line: "A goblin opens as a live tile, and the Crew tile shows every goblin." },
      { title: "Terminal, files and Git", line: "Terminals stay open, files can be browsed, and Git ships work that passed a check." },
      { title: "Help and the tour", line: "Help holds ways to start and the keys worth knowing, and starts the tour." },
      { title: "Agents from the registry", line: "Settings installs agents from the registry and probes each before its first quest." },
      { title: "Agent sign-in", line: "Sign in uses each agent's own methods, in a terminal tile or your browser." },
      { title: "Provider keys", line: "A key saved once is kept encrypted and signs in the agents that read it." },
      { title: "Away mode", line: "Shift Tab switches to Away, and the CEO decides for you while you are out." },
      { title: "Return report", line: "Turning Away off shows what finished and what was decided, each with Change." },
      { title: "A worktree per quest", line: "Each quest works in its own worktree, and cleanup refuses work that has not landed." },
      { title: "Sandboxed agents", line: "On Linux and in WSL every agent runs inside Bubblewrap with a home of its own." },
    ],
    next: ["Live agent qualification", "The decision model", "The context layer", "The phone's new pairing", "A goblin's own screen", "The merge train", "The macOS sandbox"],
  },
];

export const PHONE_HELP = {
  tailnet: "Your phone reaches this machine only inside your tailnet, served by this command you run yourself.",
} as const;

export const PLAN_REVIEW = {
  intro: (proposer: string) => `The ${proposer} gets them all at once when you send`,
  howToMark: "Select words, a stage or a spot on a picture",
  howToMarkWithoutPictures: "Select words or a stage",
  approve: (proposer: string) => `The ${proposer} starts the plan as written`,
  decline: (proposer: string) => `The ${proposer} drops the plan`,
  send: (proposer: string) => `The ${proposer} revises the plan and proposes it again`,
  answeredOnly: (proposer: string) => `Every question has an answer. Send them so the ${proposer} can revise the plan with them`,
} as const;
