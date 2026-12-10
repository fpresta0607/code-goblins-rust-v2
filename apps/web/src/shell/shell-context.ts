import { createContext, useContext } from "react";
import type { AttachmentStore } from "../chat-attachments";
import type { DraftStore } from "../chat-drafts";
import type { DecisionModelLink } from "../decision-model-api";
import type { OperationIntents } from "../operation-intents";
import type { ShowsClient } from "../shows-api";
import type { Theme } from "../theme";
import type { IdeaId } from "../ui/help/help-content";
import type { SettingsSectionId } from "../ui/settings-sections";
import type { Decisions } from "../use-decisions";
import type { Chat, Project, WorkspaceClient } from "../workspace-api";
import type { CrewMember, CrewSources } from "./crew-model";
import type { ShowFeed } from "./shows-model";
import type { Away } from "./use-away";
import type { TourEvent, TourState } from "./tour-model";
import type { CopiedPoint } from "./use-copy-on-select";
import type { Dictation } from "./use-dictation";
import type { FirstRun } from "./use-first-run";
import type { MergeTrains } from "./use-merge-trains";
import type { TileArea } from "./use-tile-area";
import type { WhatsNew } from "./use-whats-new";

export type Shell = {
  token: string;
  api: WorkspaceClient;
  drafts: DraftStore;
  attachments: AttachmentStore;
  intents: OperationIntents;
  commandIntents: OperationIntents;
  isFresh: boolean;
  refresh: () => void;
  chats: readonly Chat[];
  projects: readonly Project[];
  ceoChat: Chat | undefined;
  crew: readonly CrewMember[];
  crewSources: CrewSources;
  shows: ShowFeed | null;
  showsClient: ShowsClient;
  decisionModel: DecisionModelLink;
  decisions: Decisions;
  mergeTrains: MergeTrains;
  waitingCount: number;
  away: Away;
  whatsNew: WhatsNew;
  theme: Theme;
  setTheme: (theme: Theme) => void;
  isPhone: boolean;
  tiles: TileArea;
  dictation: Dictation;
  copyText: (text: string, at: CopiedPoint) => void;
  firstRun: FirstRun;
  tour: TourState;
  moveTour: (event: TourEvent) => void;
  openIdea: (id: IdeaId) => void;
  openGoblin: (chatId: string) => void;
  openCommandCenter: () => void;
  /** Opens Settings at a section, or where it was left. */
  openSettings: (section?: SettingsSectionId) => void;
  /** Absent once first run is over: a project is added on its projects card. */
  addProject?: () => void;
  setUpCeo?: () => void;
  openUsage: (chatId: string | null) => void;
  showHome: () => void;
  showCeo: () => void;
  newQuest: () => void;
};

export const ShellContext = createContext<Shell | null>(null);

export function useShell(): Shell {
  const shell = useContext(ShellContext);
  if (!shell) throw new Error("The shell context is missing");
  return shell;
}
