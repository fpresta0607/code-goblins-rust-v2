import type { EditsView, OverlapView, QuestWorkView } from "../ui/quests/edit-types";
import type { QuestDetailView, QuestGroupView, QuestRowView } from "../ui/quests/quest-types";
import { WaitingReason } from "../ui/quests/waiting-reason";
import { LOGIN_DETAIL, NO_STAGES_DETAIL } from "./quest-panel-fixtures";

const LOGIN = { taskId: "login-fix", title: "Login timeout fix" };
const REMEMBER = { taskId: "remember-me", title: "Remember me" };
const TOKENS = { taskId: "token-cleanup", title: "Token cleanup" };
const IDLE = { busyOverlapId: null, failure: null } as const;
const QUEUED_REASON = 'waiting for quest login-fix "Login timeout fix": it claims "src/auth", which overlaps this work\'s claim "src"';
const HELD_REASON = "held before its next step: its edits in src/auth/session.rs meet those of Login timeout fix, and the CEO decides which continues";

const UNDECIDED: OverlapView = {
  id: "overlap-session",
  path: "src/auth/session.rs",
  marginLines: 3,
  quests: [
    { quest: LOGIN, lines: "Lines 40-52, 88", isThisQuest: true, canContinue: true },
    { quest: REMEMBER, lines: "Lines 44-60", isThisQuest: false, canContinue: true },
  ],
  decision: null,
};

const BY_CEO: OverlapView = {
  id: "overlap-refresh",
  path: "src/auth/refresh.rs",
  marginLines: 3,
  quests: [
    { quest: LOGIN, lines: "Whole file", isThisQuest: true, canContinue: false },
    { quest: REMEMBER, lines: "Before line 12", isThisQuest: false, canContinue: true },
  ],
  decision: { continues: LOGIN, by: "ceo", reason: "The timeout fix is nearly reviewed, and Remember me can start again from it" },
};

const BY_OWNER: OverlapView = {
  id: "overlap-tokens",
  path: "src/auth/tokens.rs",
  marginLines: 3,
  quests: [
    { quest: LOGIN, lines: "Line 7", isThisQuest: true, canContinue: false },
    { quest: TOKENS, lines: "Lines 1-30", isThisQuest: false, canContinue: false },
  ],
  decision: { continues: TOKENS, by: "owner", reason: "Token cleanup removes the code both quests touch" },
};

const EDITS: EditsView = {
  files: [
    { id: "src/auth/session.rs", path: "src/auth/session.rs", lines: "Lines 40-52, 88" },
    { id: "src/auth/refresh.rs", path: "src/auth/refresh.rs", lines: "Whole file" },
    { id: "tests/login.spec.ts", path: "tests/login.spec.ts", lines: "Lines 10-14, before 31" },
  ],
  moreFiles: 0,
  emptyNote: null,
  incomplete: null,
  reported: [
    { path: "src/auth/session.rs", goblin: "Pip" },
    { path: "docs/auth.md", goblin: "Pip" },
  ],
  moreReported: 0,
  overlaps: [UNDECIDED, BY_CEO, BY_OWNER],
  moreOverlaps: 0,
};

const ready = (edits: EditsView): QuestWorkView["edits"] => ({ status: "ready", data: edits });

export const NEW_SESSION_WORK: QuestWorkView = {
  assignment: { choice: "new", behind: null, reason: "No running quest touches the session code" },
  waitsFor: null,
  edits: ready(EDITS),
  decision: IDLE,
};

export const QUEUED_WORK: QuestWorkView = {
  assignment: { choice: "queue", behind: LOGIN, reason: "The banner reads the timeout the fix is changing" },
  waitsFor: LOGIN,
  edits: null,
  decision: IDLE,
};

export const JOINED_WORK: QuestWorkView = {
  assignment: { choice: "join", behind: LOGIN, reason: "Pip already has the session open, and the test belongs with the fix" },
  waitsFor: { taskId: "login-fix-2", title: null },
  edits: null,
  decision: IDLE,
};

export const HELD_WORK: QuestWorkView = {
  assignment: { choice: "new", behind: null, reason: "Remember me starts from the sign-in form" },
  waitsFor: null,
  edits: ready({
    ...EDITS,
    files: [{ id: "src/auth/session.rs", path: "src/auth/session.rs", lines: "Lines 44-60" }],
    moreFiles: 512,
    incomplete: { reason: "more files changed than the engine records" },
    reported: [],
    overlaps: [
      { ...UNDECIDED, quests: [...UNDECIDED.quests].reverse().map((quest) => ({ ...quest, isThisQuest: !quest.isThisQuest })) },
      { ...BY_CEO, quests: [...BY_CEO.quests].reverse().map((quest) => ({ ...quest, isThisQuest: !quest.isThisQuest })) },
    ],
  }),
  decision: IDLE,
};

export const REFUSED_WORK: QuestWorkView = {
  ...NEW_SESSION_WORK,
  decision: { busyOverlapId: null, failure: { overlapId: "overlap-session", message: "deciding this would leave three quests each waiting on the next" } },
};

export const DECIDING_WORK: QuestWorkView = { ...NEW_SESSION_WORK, decision: { busyOverlapId: "overlap-session", failure: null } };

export const UNREADABLE_WORK: QuestWorkView = { ...NEW_SESSION_WORK, edits: { status: "error", message: "The controller returned changes this screen does not understand." } };

export const OLDER_ENGINE_WORK: QuestWorkView = { ...NEW_SESSION_WORK, edits: { status: "unavailable" } };

const row = (quest: QuestRowView): QuestGroupView[] => [{ id: "atlas", name: "atlas", quests: [quest], rules: null }];

export const LOGIN_ROW = row({ id: "login-fix", persona: "reviewer", state: "working", title: "Login timeout fix", detail: "Moss" });
export const HELD_ROW = row({ id: "remember-me", persona: "builder", state: "waiting", title: "Remember me", detail: <WaitingReason reason={HELD_REASON} isHeld /> });
export const QUEUED_ROW = row({ id: "session-banner", persona: "general", state: "idle", title: "Session expiry banner", detail: <WaitingReason reason={QUEUED_REASON} /> });
export const JOINED_ROW = row({ id: "expired-test", persona: "general", state: "idle", title: "Cover the expired case", detail: <WaitingReason reason="waiting for the next safe boundary of Login timeout fix" /> });

export const HELD_DETAIL: QuestDetailView = { ...LOGIN_DETAIL, title: "Remember me", tier: null };
export const QUEUED_DETAIL: QuestDetailView = { ...NO_STAGES_DETAIL, title: "Session expiry banner" };
export const JOINED_DETAIL: QuestDetailView = { ...NO_STAGES_DETAIL, title: "Cover the expired case" };
