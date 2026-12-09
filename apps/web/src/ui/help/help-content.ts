import type { IconName } from "../../Icon";

export type HelpStartId = "quest" | "card" | "away" | "tile";
export type HelpStart = { id: HelpStartId; icon: IconName; name: string; detail: string };
export type HelpKey = { keys: readonly string[]; label: string };
export type Idea = { id: string; icon: IconName; name: string; detail: string; text: string; press: string };
export type ReleaseChange = { title: string; line: string };
export type ReleaseNote = { version: string; changes: readonly ReleaseChange[] };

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
    version: "2.0.0-1",
    changes: [
      { title: "One CEO", line: "You talk to one CEO, and it sends goblins to do the work." },
      { title: "Command Center", line: "Anything that needs you waits there as one card." },
      { title: "Title count", line: "The window title counts the cards waiting for you." },
      { title: "Notifications", line: "Settings can turn on a desktop notification for each new card." },
      { title: "Tiles", line: "A goblin, a terminal, files or Git open as tiles beside the CEO." },
    ],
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
