import { createContext, useContext } from "react";
import type { DraftStore } from "../chat-drafts";
import type { OperationIntents } from "../operation-intents";
import type { Theme } from "../theme";
import type { ComposerMode } from "../ui/composer-mode";
import type { Decisions } from "../use-decisions";
import type { Chat, Project, WorkspaceClient } from "../workspace-api";
import type { CrewMember, CrewSources } from "./crew-model";
import type { FirstRunState } from "./first-run-cards";
import type { TileArea } from "./use-tile-area";

export type Shell = {
  /** The token this page was served with. Every controller client is made from it. */
  token: string;
  api: WorkspaceClient;
  drafts: DraftStore;
  intents: OperationIntents;
  isFresh: boolean;
  refresh: () => void;
  chats: readonly Chat[];
  projects: readonly Project[];
  /** The CEO's one conversation, once a CEO is assigned. */
  ceoChat: Chat | undefined;
  crew: readonly CrewMember[];
  crewSources: CrewSources;
  decisions: Decisions;
  mode: ComposerMode;
  setMode: (mode: ComposerMode) => void;
  theme: Theme;
  setTheme: (theme: Theme) => void;
  isPhone: boolean;
  tiles: TileArea;
  /** Where the first run is. It is kept here so that turning a phone or opening a tile does not start the walk again. */
  firstRun: FirstRunState;
  setFirstRun: (state: FirstRunState) => void;
  openGoblin: (chatId: string) => void;
  openCommandCenter: () => void;
  /** Opens the Usage tile, on one goblin's context when a chat is given. */
  openUsage: (chatId: string | null) => void;
  showHome: () => void;
  /** Shows the CEO's conversation. */
  showCeo: () => void;
  /** Goes to the CEO's composer, ready for a new quest. */
  newQuest: () => void;
};

export const ShellContext = createContext<Shell | null>(null);

export function useShell(): Shell {
  const shell = useContext(ShellContext);
  if (!shell) throw new Error("The shell context is missing");
  return shell;
}
