import { HarnessMark } from "../ui/harness-mark";
import type { ProjectRule } from "../settings-api";
import type { Loadable } from "../ui/loadable";
import type { QuestCheckView, QuestDetailView, QuestGroupView, QuestRowView, QuestStageView } from "../ui/quests/quest-types";
import { WaitingReason } from "../ui/quests/waiting-reason";

const COMMIT = "4f2a91c";

const passed = (id: string, name: string, parts: Partial<QuestCheckView> = {}): QuestCheckView => ({
  id,
  name,
  result: "passed",
  resultText: "passed",
  byline: `Run by the engine on commit ${COMMIT}`,
  evidence: { command: null, output: [], findings: [], facts: [{ label: "Receipt", value: `receipt-${id}` }] },
  ...parts,
});

const notRun = (id: string, name: string, runner: string): QuestCheckView => ({ id, name, result: "not_run", resultText: "not run", byline: `To be run by ${runner}`, evidence: null });

const ready = (checks: readonly QuestCheckView[]): QuestStageView["checks"] => ({ status: "ready", data: checks });

export const QUEST_ROWS: readonly QuestRowView[] = [
  { id: "login", persona: "reviewer", state: "working", title: "Login timeout fix", detail: (
      <>
        Moss
        <HarnessMark harness="claude" className="ml-1 size-3" />
      </>
    ),
  },
  { id: "export", persona: "builder", state: "working", title: "Export speed", detail: <WaitingReason reason="waiting for a running task to finish: this machine runs 1 session at once" /> },
  { id: "banner", persona: "general", state: "idle", title: "Show the retry banner", detail: <WaitingReason reason="waiting for recorded Ready dependencies" /> },
];

export const LOGIN_DETAIL: QuestDetailView = {
  title: "Login timeout fix",
  tier: "Standard checking",
  rows: [
    [{ id: "plan", name: "Plan", persona: "planner", state: "done", isReached: true, checks: ready([passed("acceptance-written", "Acceptance written", { resultText: "4 checks" })]) }],
    [
      {
        id: "build",
        name: "Build",
        persona: "builder",
        state: "done",
        isReached: true,
        checks: ready([
          passed("type-check", "Type check", { evidence: { command: "npx tsc --noEmit", output: [], findings: [], facts: [{ label: "Receipt", value: "receipt-types" }] } }),
          passed("unit-tests", "Unit tests", { resultText: "212 passed", evidence: { command: "npm test", output: ["tests 212", "pass 212", "fail 0"], findings: [], facts: [{ label: "Receipt", value: "receipt-units" }] } }),
          passed("rules", "Rules", { resultText: "6 hold" }),
        ]),
      },
    ],
    [
      { id: "review", name: "Review", persona: "reviewer", goblin: "Moss the reviewer", state: "working", isReached: true, checks: ready([passed("review", "Review", { byline: `Run by Moss on commit ${COMMIT}`, resultText: "approved" }), notRun("security", "Security review", "Moss")]) },
      {
        id: "test",
        name: "Test",
        persona: "tester",
        state: "failed",
        isReached: true,
        checks: ready([
          {
            id: "acceptance-tests",
            name: "Acceptance tests",
            result: "failed",
            resultText: "1 of 4 failed",
            byline: `Run by the engine on commit ${COMMIT}`,
            evidence: {
              command: "npm run test:browser",
              output: ["login keeps the session after 30 minutes", "expected the dashboard, found the sign-in page"],
              findings: ["The refresh timer starts after the token has expired"],
              facts: [{ label: "Receipt", value: "receipt-acceptance-tests" }],
            },
          },
          notRun("product-test", "Product test", "the tester"),
        ]),
      },
    ],
    [{ id: "finish", name: "Finish", persona: "finisher", state: "idle", isReached: false, checks: ready([notRun("merge-train", "Merge train", "the engine")]) }],
  ],
};

export const LIVE_TODAY_DETAIL: QuestDetailView = {
  title: "Login timeout fix",
  tier: null,
  rows: [
    [{ id: "plan", name: "Plan", persona: "planner", state: "done", isReached: true, checks: { status: "unavailable" } }],
    [{ id: "build", name: "Build", persona: "builder", state: "done", isReached: true, checks: { status: "unavailable" } }],
    [
      {
        id: "test",
        name: "Test",
        persona: "tester",
        state: "failed",
        isReached: true,
        checks: ready([
          {
            id: "verify-2",
            name: "Project checks",
            result: "failed",
            resultText: "failed",
            byline: "Run by the engine on commit 9b1d3e7",
            evidence: {
              command: "cargo test checkout",
              output: ["test checkout::retry_twice failed"],
              findings: [],
              facts: [
                { label: "Receipt", value: "verify-2" },
                { label: "Environment", value: "local-default-v1" },
              ],
            },
          },
        ]),
      },
    ],
  ],
};

const withChecks = (checks: QuestStageView["checks"]): QuestDetailView => ({
  title: "Login timeout fix",
  tier: null,
  rows: [
    [{ id: "plan", name: "Plan", persona: "planner", state: "done", isReached: true, checks }],
    [{ id: "build", name: "Build", persona: "builder", state: "working", isReached: true, checks }],
  ],
});

export const LOADING_DETAIL = withChecks({ status: "loading" });
export const ERROR_DETAIL = withChecks({ status: "error", message: "The controller did not answer" });
export const NO_STAGES_DETAIL: QuestDetailView = { title: "Show the retry banner", tier: null, rows: [] };

const ORPHAN_ROW: QuestRowView = { id: "orphan", persona: "general", state: "idle", title: "Clean old branches", detail: "Goblin" };

export function questGroupsWith(atlasRules: Loadable<readonly ProjectRule[]>, studioRules: Loadable<readonly ProjectRule[]>): QuestGroupView[] {
  return [
    { id: "atlas", name: "atlas", quests: QUEST_ROWS.slice(0, 2), rules: atlasRules },
    { id: "studio", name: "studio", quests: QUEST_ROWS.slice(2), rules: studioRules },
    { id: "", name: null, quests: [ORPHAN_ROW], rules: null },
  ];
}
