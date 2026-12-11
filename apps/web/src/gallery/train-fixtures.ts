import { readTrain, type Hold, type Train, type TrainEntry } from "../merge-train-api";
import { landingCardView, landingNeeds, PLAIN_REMOVAL, trainGroups, type ProjectTrain } from "../shell/merge-train-model";
import type { LandingCardView, RemovalState, TrainGroupView } from "../ui/train/train-types";
import PINNED from "./merge-train.json";

const SHOWN_AT = Date.UTC(2026, 11, 9, 12, 0);
const TIME_ZONE = "UTC";
const POSSIBLE_MERGE = "the owner removed it while a push or a merge of its pull request may have happened; inspect the pull request before landing the task again";
const NAMES: Readonly<Record<string, string>> = { atlas: "Atlas", studio: "Studio", harbor: "Harbor", orchard: "Orchard", meadow: "Meadow", summit: "Summit", canyon: "Canyon" };
const projectName = (projectId: string) => NAMES[projectId] ?? projectId;

const landing = (id: string, position: number, title: string, state: TrainEntry["state"], parts: Partial<TrainEntry> = {}): TrainEntry => ({
  id: `land-${id}`,
  position,
  task_id: id,
  title,
  state,
  lander: "ceo",
  head: null,
  reason: null,
  note: null,
  deadline_ms: null,
  pull_request_url: null,
  checks: "pending",
  ...parts,
});

export const PINNED_TRAIN = readTrain(PINNED, "atlas");

const train = (projectId: string, entries: readonly TrainEntry[], openNotListed = 0, hold: Hold | null = null): Train => ({ project_id: projectId, hold, entries: [...entries], open_not_listed: openNotListed });

const EVERY_STATE: readonly Train[] = [
  train(
    "studio",
    [
      landing("readme", 1, "Readme refresh", "removed", { reason: PLAIN_REMOVAL }),
      landing("avatar", 2, "Avatar upload", "removed", { reason: POSSIBLE_MERGE, head: "5e".repeat(20) }),
      landing("palette", 3, "Palette contrast", "committing", { deadline_ms: SHOWN_AT + 45 * 60_000 }),
      landing("cards", 4, "Card spacing", "queued"),
    ],
    2,
  ),
  train("harbor", [landing("fonts", 1, "Font loading", "verifying", { head: "6f".repeat(20), deadline_ms: SHOWN_AT + 11 * 60 * 60_000, note: "the host did not answer" })]),
  train("canyon", [landing("tokens", 1, "Token rename", "updating", { head: "ad".repeat(20), deadline_ms: SHOWN_AT + 40 * 60_000 })]),
  train("orchard", [landing("icons", 1, "Icon sprite", "shipping", { head: "7a".repeat(20), deadline_ms: SHOWN_AT + 30 * 60_000 })]),
  train("meadow", [landing("theme", 1, "Theme switch", "merging", { head: "8b".repeat(20), deadline_ms: SHOWN_AT + 50 * 60_000 })]),
  train("summit", [landing("motion", 1, "Reduced motion", "requested", { head: "9c".repeat(20), deadline_ms: SHOWN_AT + 20 * 60 * 60_000 })]),
];

const ready = (shown: Train): ProjectTrain => ({ projectId: shown.project_id, train: shown, readFailure: null });
const OUT_OF_DATE: ProjectTrain = { projectId: "atlas", train: PINNED_TRAIN, readFailure: "The controller returned a merge train this screen does not understand." };
const groups = (trains: readonly ProjectTrain[]): TrainGroupView[] => trainGroups(trains, [], projectName, SHOWN_AT, TIME_ZONE);

export const PINNED_GROUPS = groups([ready(PINNED_TRAIN)]);
export const EVERY_STATE_GROUPS = groups(EVERY_STATE.map(ready));
export const HELD_GROUPS = groups([ready(train("studio", [], 0, { reason: "the release is frozen until the demo ends", held_at_ms: SHOWN_AT - 3 * 60 * 60_000 }))]);
export const UNREADABLE_GROUPS = groups([{ projectId: "atlas", train: null, readFailure: "The controller returned a merge train this screen does not understand." }]);
export const OUT_OF_DATE_GROUPS = groups([OUT_OF_DATE]);
export const IDLE_REMOVAL: RemovalState = { busyEntryId: null, failure: null };
export const REMOVING: RemovalState = { busyEntryId: "land-docs", failure: null };
export const REFUSED: RemovalState = {
  busyEntryId: null,
  failure: { entryId: "land-docs", message: "Removing a merge train entry is the owner's alone, and while Away is on or its switch cannot be read Goblins does not do it; the owner turns Away off first" },
};

const NEEDS = landingNeeds([PINNED_TRAIN, ...EVERY_STATE].map(ready), []);
export const LANDING_CARDS: readonly LandingCardView[] = NEEDS.map((need) => landingCardView(need, need.need === "failed" ? "builder" : "reviewer", projectName(need.projectId), SHOWN_AT, TIME_ZONE));
export const REMOVABLE_CARD: LandingCardView = LANDING_CARDS[0];
export const OUT_OF_DATE_CARD: LandingCardView = landingCardView(landingNeeds([OUT_OF_DATE], [])[0], "reviewer", projectName("atlas"), SHOWN_AT, TIME_ZONE);
