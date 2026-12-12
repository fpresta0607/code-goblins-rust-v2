import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { createAttachmentStore } from "../chat-attachments";
import { createDraftStore } from "../chat-drafts";
import { createDecisionModelClient, type DecisionModel } from "../decision-model-api";
import { createOwnerCardsClient } from "../owner-cards-api";
import { createOperationIntents } from "../operation-intents";
import { ownerToken } from "../owner-session";
import { createShowsClient } from "../shows-api";
import { TEXT_ZOOM_STORAGE_KEY, applyTextZoom, readTextZoom } from "../text-zoom";
import { applyTheme, persistTheme, readTheme, type Theme } from "../theme";
import type { IdeaId } from "../ui/help/help-content";
import { joinClasses } from "../ui/join-classes";
import { readSettingsSection, type SettingsSectionId } from "../ui/settings-sections";
import { UpdateNotice } from "../ui/settings/update-notice";
import { Wall, type Scene } from "../ui/wall";
import { useDecisions } from "../use-decisions";
import { usePhone } from "../use-phone";
import { createWorkspaceClient, type Chat } from "../workspace-api";
import { windowTitle } from "./attention-model";
import { AwayReturn } from "./away-return";
import { CeoArea } from "./ceo-area";
import { CopiedNote } from "./copied-note";
import { UnsavedNote } from "./unsaved-note";
import { buildCrew, ceoState, type CrewSources } from "./crew-model";
import { CrewSidebar } from "./crew-sidebar";
import { DecisionAlert } from "./decision-alert";
import { isCeoRunning } from "./first-run-cards";
import { landingNeeds } from "./merge-train-model";
import { projectChoices } from "./project-choices";
import type { HomeBlocker } from "./home-composer";
import { ShellContext, type Shell } from "./shell-context";
import { TileView } from "./tile-view";
import { PREFERENCES, unsavedPreferences } from "./preferences";
import { IDEA_TARGETS, isTourShown, nextTourState, offerTour, persistTour, readTour, type TourEvent, type TourState } from "./tour-model";
import { ownerTerminalId } from "./terminal-model";
import { useShellData, type ShellData } from "./use-shell-data";
import { useCopyOnSelect } from "./use-copy-on-select";
import { useDictation } from "./use-dictation";
import { useFirstRun } from "./use-first-run";
import { useAway } from "./use-away";
import { useCardNotifications } from "./use-card-notifications";
import { useMergeTrains } from "./use-merge-trains";
import { useTileArea } from "./use-tile-area";
import { useUpdateNotice } from "./use-update-notice";
import { useWhatsNew } from "./use-whats-new";
import { WhatsNewPanel } from "./whats-new-panel";

const SIDEBAR_STORAGE_KEY = "goblins-sidebar";
const ROOT_CLASSES = "ui h-dvh overflow-hidden bg-canvas font-body text-sm text-text";

function homeBlocker(data: ShellData, ceoChat: Chat | undefined): HomeBlocker | null {
  if (!data.isLoaded) return data.error ? { text: data.error, tone: "danger", isFirstRun: false } : { text: "Opening the workshop", tone: "muted", isFirstRun: false };
  if (data.ceo && !ceoChat) return { text: "The CEO's conversation is missing", tone: "danger", isFirstRun: false };
  if (!isCeoRunning(data.ceo, ceoChat)) return { text: "No CEO yet", tone: "muted", isFirstRun: true };
  return null;
}

/** The application shell: the crew, the CEO, and the tiles opened beside it. */
export function ShellApp() {
  const [token] = useState(() => ownerToken());
  const [api] = useState(() => createWorkspaceClient(token));
  const generation = useSyncExternalStore(unsavedPreferences.subscribe, unsavedPreferences.generation);
  const drafts = useMemo(() => createDraftStore(PREFERENCES), [generation]);
  const attachments = useMemo(() => createAttachmentStore(PREFERENCES), [generation]);
  const [intents] = useState(() => createOperationIntents(() => `operation-${crypto.randomUUID()}`));
  const [commandIntents] = useState(() => createOperationIntents(() => ownerTerminalId(crypto.randomUUID())));
  const [showsClient] = useState(() => createShowsClient(token));
  const [decisionModelClient] = useState(() => createDecisionModelClient(token));
  const [ownerCardsClient] = useState(() => createOwnerCardsClient(token));
  const [decisionModelVersion, setDecisionModelVersion] = useState(0);
  const invalidateDecisionModel = useCallback(() => setDecisionModelVersion((version) => version + 1), []);
  const decisionModelServed = useRef(false);
  const lastDecisionModel = useRef<DecisionModel | null>(null);
  const decisionModel = useMemo(
    () => ({ client: decisionModelClient, version: decisionModelVersion, invalidate: invalidateDecisionModel, wasServed: decisionModelServed, lastSettings: lastDecisionModel }),
    [decisionModelClient, decisionModelVersion, invalidateDecisionModel],
  );
  const data = useShellData(api, showsClient);
  const trainProjectIds = useMemo(() => projectChoices(data.projects, data.tasks).projects.map((project) => project.id), [data.projects, data.tasks]);
  const mergeTrains = useMergeTrains(token, trainProjectIds);
  const landings = useMemo(() => landingNeeds(mergeTrains.trains, data.tasks), [mergeTrains.trains, data.tasks]);
  const decisions = useDecisions(api, intents, decisionModel, landings, ownerCardsClient);
  const updateNotice = useUpdateNotice(token);
  const tiles = useTileArea();
  const dictation = useDictation(api);
  const copied = useCopyOnSelect();
  const isPhone = usePhone();
  const away = useAway(token);
  const isUnsaved = useSyncExternalStore(unsavedPreferences.subscribe, unsavedPreferences.isUnsaved);
  const [tour, setTour] = useState<TourState>(() => readTour(PREFERENCES));
  const [theme, setThemeState] = useState<Theme>(() => {
    const stored = readTheme(localStorage);
    applyTheme(stored, document.documentElement);
    return stored;
  });
  const [isSidebarCollapsed, setIsSidebarCollapsed] = useState(() => localStorage.getItem(SIDEBAR_STORAGE_KEY) === "collapsed");
  // Where the owner is: Home, the CEO conversation, or the tile last asked for.
  const [view, setView] = useState<"home" | "ceo" | "tile">("home");
  const [focusRevision, setFocusRevision] = useState(0);
  const [acknowledgedIds, setAcknowledgedIds] = useState<ReadonlySet<string>>(() => new Set());

  // The classic workspace and the gallery manage their own look.
  useEffect(() => () => applyTheme("night", document.documentElement), []);
  useLayoutEffect(() => {
    applyTextZoom(readTextZoom(localStorage), document.documentElement);
    return () => applyTextZoom(0, document.documentElement);
  }, []);
  useEffect(() => {
    const follow = (event: StorageEvent) => {
      if (event.key === TEXT_ZOOM_STORAGE_KEY) applyTextZoom(readTextZoom(localStorage), document.documentElement);
    };
    window.addEventListener("storage", follow);
    return () => window.removeEventListener("storage", follow);
  }, []);
  useEffect(() => persistTour(tour, PREFERENCES), [tour]);

  const { openLauncher, focus } = tiles;
  useEffect(() => {
    if (focus.revision > 0) setView("tile");
  }, [focus.revision]);

  const toggleSidebar = () => {
    localStorage.setItem(SIDEBAR_STORAGE_KEY, isSidebarCollapsed ? "open" : "collapsed");
    setIsSidebarCollapsed(!isSidebarCollapsed);
  };

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      const key = event.key.toLowerCase();
      if (key !== "k" && key !== "b") return;
      event.preventDefault();
      if (key === "k") openLauncher(null);
      else toggleSidebar();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  const { queue } = decisions;
  const waitingCount = away.isSilencing ? 0 : queue.length;
  useEffect(() => {
    document.title = windowTitle(waitingCount);
    return () => {
      document.title = windowTitle(0);
    };
  }, [waitingCount]);

  const isCommandCenterOpen = tiles.tiles.some((tile) => tile.content.kind === "command-center");
  useEffect(() => {
    if (!isCommandCenterOpen) return;
    setAcknowledgedIds((current) => (queue.every((decision) => current.has(decision.id)) ? current : new Set([...current, ...queue.map((decision) => decision.id)])));
  }, [isCommandCenterOpen, queue]);

  const waitingChatIds = useMemo(
    () => queue.flatMap((decision) => (decision.kind === "permission" ? [decision.permission.chat_id] : decision.kind === "plan" ? [decision.proposal.chat_id] : [])),
    [queue],
  );
  const { chats, tasks, projects, ceo, isFresh } = data;
  const crewSources = useMemo<CrewSources>(
    () => ({ chats, tasks, projects, ceo, waitingChatIds, isFresh, nowMs: Date.now() }),
    [chats, tasks, projects, ceo, waitingChatIds, isFresh],
  );
  const crew = useMemo(() => buildCrew(crewSources), [crewSources]);
  const ceoChat = chats.find((chat) => chat.id === ceo?.chat_id);
  const isWhatsNewHeld =
    !data.isLoaded || decisions.isLoading || decisions.error !== "" || queue.length > 0 || away.mode !== "ask" || away.report !== null || !isCeoRunning(ceo, ceoChat) || isTourShown(tour);
  const whatsNew = useWhatsNew(isWhatsNewHeld);
  const moveTour = (event: TourEvent) => setTour((current) => nextTourState(current, event));
  const isFirstRunNeeded = data.isLoaded && !isCeoRunning(ceo, ceoChat);
  const firstRun = useFirstRun({
    token,
    api,
    ceo,
    projects,
    isNeeded: isFirstRunNeeded,
    refresh: data.refresh,
    openTerminal: (sessionId) => tiles.open({ kind: "terminal", sessionId }),
    onFinish: () => setTour((current) => offerTour(current, PREFERENCES)),
  });
  const ceoGoblinState = ceoState(ceoChat, isFresh, ceoChat !== undefined && waitingChatIds.includes(ceoChat.id));

  const showCeoColumn = (next: "home" | "ceo") => {
    setView(next);
    if (tiles.layout.maximizedId !== null) tiles.toggleMaximized(tiles.layout.maximizedId);
  };
  const newQuest = () => {
    showCeoColumn("home");
    setFocusRevision((revision) => revision + 1);
  };
  const openCommandCenter = () => tiles.open({ kind: "command-center" });
  const openSettings = (section?: SettingsSectionId) => tiles.open({ kind: "settings", section: section ?? readSettingsSection(PREFERENCES) });
  useCardNotifications({
    queue,
    isRead: data.isLoaded && !decisions.isLoading && !decisions.error,
    isQuiet: away.mode !== "ask",
    crewSources,
    onOpen: (decisionId) => {
      decisions.pinCard(decisionId);
      openCommandCenter();
    },
  });
  const openIdea = (id: IdeaId) => {
    const target = IDEA_TARGETS[id];
    if (target.kind === "ceo") showCeoColumn("ceo");
    if (target.kind === "tile") tiles.open(target.content);
    if (target.kind === "away") away.turnOn();
  };
  const shell: Shell = {
    token,
    api,
    drafts,
    attachments,
    intents,
    commandIntents,
    isFresh,
    refresh: data.refresh,
    chats,
    projects,
    ceoChat,
    crew,
    crewSources,
    shows: data.shows,
    showsClient,
    decisionModel,
    decisions,
    mergeTrains,
    waitingCount,
    away,
    whatsNew,
    theme,
    setTheme: (next) => {
      applyTheme(next, document.documentElement);
      persistTheme(next, localStorage);
      setThemeState(next);
    },
    isPhone,
    tiles,
    dictation,
    copyText: copied.copy,
    firstRun,
    tour,
    moveTour,
    openIdea,
    openGoblin: (chatId) => tiles.open({ kind: "goblin", chatId }),
    openCommandCenter,
    openSettings,
    addProject: isFirstRunNeeded
      ? () => {
          firstRun.go("projects");
          showCeoColumn("ceo");
        }
      : undefined,
    setUpCeo: isFirstRunNeeded ? () => showCeoColumn("ceo") : undefined,
    openUsage: (chatId) => tiles.open({ kind: "usage", chatId }),
    showHome: () => setView("home"),
    showCeo: () => showCeoColumn("ceo"),
    newQuest,
  };

  const blocker = homeBlocker(data, ceoChat);
  const connectionError =
    (data.isLoaded ? data.error : "") ||
    (data.wakeError ? `The CEO was not told: ${data.wakeError}` : "") ||
    updateNotice.failure ||
    away.problem;
  const unseen = isCommandCenterOpen ? undefined : queue.find((decision) => !acknowledgedIds.has(decision.id));
  const alert = away.isSilencing ? null : unseen ? (
    <DecisionAlert decision={unseen} onDismiss={() => setAcknowledgedIds((current) => new Set([...current, unseen.id]))} />
  ) : (
    <UpdateNotice updates={updateNotice.updates} isApplying={updateNotice.isApplying} onApply={updateNotice.apply} onOpen={() => openSettings("about")} onDismiss={updateNotice.dismiss} />
  );
  const focusedTile = tiles.tiles.find((tile) => tile.id === focus.tileId);
  const copiedNote = copied.notice && <CopiedNote key={copied.notice.id} notice={copied.notice} onGone={copied.clearNotice} />;
  const ceoArea = (ceoView: "home" | "chat") => (
    <CeoArea
      chat={ceoChat}
      view={ceoView}
      ceoState={ceoGoblinState}
      blocker={blocker}
      connectionError={connectionError}
      focusRevision={focusRevision}
      alert={alert}
      onSent={() => setView("ceo")}
      onOpenConversation={() => setView("ceo")}
    />
  );

  const wallScene = (isHome: boolean): Scene => (away.mode === "away" ? "afk" : isHome ? "regular" : "working");

  if (isPhone) {
    const isPhoneHome = view === "home" || (view === "tile" && !focusedTile);
    return (
      <ShellContext.Provider value={shell}>
        <div className={joinClasses(ROOT_CLASSES, "touch-targets relative isolate flex flex-col")}>
          <Wall scene={wallScene(isPhoneHome)} isVeiled />
          {view === "tile" && focusedTile ? <TileView tile={focusedTile} /> : ceoArea(view === "ceo" ? "chat" : "home")}
          {copiedNote}
          {isUnsaved && <UnsavedNote />}
          <AwayReturn />
          <WhatsNewPanel />
        </div>
      </ShellContext.Provider>
    );
  }

  const isDesktopHome = view === "home" && tiles.tiles.length === 0;
  return (
    <ShellContext.Provider value={shell}>
      <div className={joinClasses(ROOT_CLASSES, "grid", isSidebarCollapsed ? "grid-app-collapsed" : "grid-app")}>
        <CrewSidebar
          isCollapsed={isSidebarCollapsed}
          ceoState={ceoGoblinState}
          ceoDetail={ceo ? "all projects" : data.isLoaded ? "not set up" : ""}
          isCeoOpen
          crewStatus={!data.isLoaded ? (data.error ? null : "Loading the crew") : crew.length === 0 ? "No goblins at work" : null}
          onToggleCollapsed={toggleSidebar}
          onNewQuest={newQuest}
          onOpenCeo={() => showCeoColumn("ceo")}
        />
        <main className="relative isolate min-h-0 min-w-0">
          <Wall scene={wallScene(isDesktopHome)} isVeiled={!isDesktopHome} />
          {ceoArea(isDesktopHome ? "home" : "chat")}
        </main>
        {copiedNote}
        {isUnsaved && <UnsavedNote />}
        <AwayReturn />
        <WhatsNewPanel />
      </div>
    </ShellContext.Provider>
  );
}
