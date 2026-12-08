import {
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type RefObject,
} from "react";
import {
  Actions,
  DockLocation,
  Layout,
  Model,
  TabNode,
  type Action,
} from "flexlayout-react";
import { Icon } from "./Icon";
import { GoblinMark, GoblinWelcome } from "./GoblinArt";
import { APPEARANCE_KEY, PixelGoblin, readAppearance, type Appearance } from "./ArcadeUI";
import { projectForChat, roleForChat, sessionActivity } from "./session-identity";
import { CrewPane } from "./panes/crew";
import { bytes } from "./client";
import type { Project } from "./workspace-api";
import {
  defaultLayout,
  layoutKey,
  MAX_VIEWS,
  newView,
  PANE_META,
  PROJECT_SELECTION_KEY,
  readLayout,
  serializeLayout,
  selectTool,
  type PaneKind,
  type ViewConfig,
} from "./workspace-layout";
import {
  activeTurn,
  message,
  uniqueId,
  useWorkspace,
  WorkspaceProvider,
} from "./workspace-state";
import { CeoPane } from "./panes/ceo";
import { ChatPane } from "./panes/chat";
import { BoardPane, ResourcesPane, TerminalPane } from "./panes/runtime";
import {
  ChangesPane,
  ContextPane,
  FilesPane,
  ReviewPane,
  VerificationPane,
} from "./panes/project";
import { ApprovalList, BrowserPane, ConnectionsPane } from "./panes/connections";
import { TilePicker } from "./panes/tile-picker";
import { QuickConnectPane } from "./panes/quick-connect";
import { TaskBoard } from "./panes/tasks";
import { CommandCenterPane } from "./panes/command-center";
import { SetupHelp } from "./panes/setup-help";
import { WhatsNewDialog } from "./panes/whats-new";
import { SettingsPanel, CEO_STARTUP_KEY, restoreCeoPreference } from "./panes/settings";
import { Empty, ErrorText, IconButton, type PaneProps } from "./panes/shared";

type Placement = "tab" | "right" | "below" | "context";
interface WorkspaceCommands {
  open: (kind: PaneKind, reference?: string, placement?: Placement) => void;
  reset: () => void;
  split: (placement: "right" | "below") => void;
}
type ProjectNavigation = (
  id: string,
  kind: PaneKind,
  reference?: string,
) => void;
const NAVIGATION_KEY = "goblins.preferences.navigation.v1";
const getStored = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const setStored = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* Preferences are optional; runtime state remains on the server. */
  }
};
function tabs(model: Model) {
  const result: TabNode[] = [];
  model.visitNodes((node) => {
    if (node instanceof TabNode) result.push(node);
  });
  return result;
}
const PHONE_QUERY = "(max-width: 760px)";
function subscribePhone(notify: () => void) {
  const query = matchMedia(PHONE_QUERY);
  query.addEventListener("change", notify);
  return () => query.removeEventListener("change", notify);
}
// A store subscription re-reads the width after subscribing, so a resize
// between the first render and the listener is not missed.
function usePhone() {
  return useSyncExternalStore(subscribePhone, () => matchMedia(PHONE_QUERY).matches);
}

export function Home() {
  const commands = useRef<WorkspaceCommands | null>(null);
  const navigation = useRef<ProjectNavigation | null>(null);
  const open = useCallback(
    (kind: PaneKind, reference?: string, placement: "context" | "right" = "context") =>
      commands.current?.open(kind, reference, placement),
    [],
  );
  const openProject = useCallback(
    (id: string, kind: PaneKind, reference?: string) =>
      navigation.current?.(id, kind, reference),
    [],
  );
  return (
    <WorkspaceProvider onOpen={open} onProject={openProject}>
      <HomeShell commands={commands} navigation={navigation} />
    </WorkspaceProvider>
  );
}

function HomeShell({
  commands,
  navigation,
}: {
  commands: RefObject<WorkspaceCommands | null>;
  navigation: RefObject<ProjectNavigation | null>;
}) {
  const {
    api,
    projects,
    chats,
    ceoBinding,
    taskRecords,
    crewFresh,
    resources,
    connected,
    error,
    previewReloadRequired,
    refresh,
    open,
  } = useWorkspace();
  const [projectId, setProjectId] = useState(
    () => getStored(PROJECT_SELECTION_KEY) || "",
  );
  const [sidebar, setSidebar] = useState(() => getStored(NAVIGATION_KEY) === "open");
  useEffect(() => { setStored(NAVIGATION_KEY, sidebar ? "open" : "closed"); }, [sidebar]);
  const [mobileSidebar, setMobileSidebar] = useState(false);
  const [register, setRegister] = useState(false);
  const [help, setHelp] = useState(false);
  const [whatsNew, setWhatsNew] = useState(false);
  const [settings, setSettings] = useState(false);
  const [restoreCeo, setRestoreCeo] = useState(restoreCeoPreference);
  const [appearance, setAppearance] = useState<Appearance>(readAppearance);
  useEffect(() => { document.documentElement.dataset.appearance = appearance; }, [appearance]);
  const chooseAppearance = (value: Appearance) => { setAppearance(value); setStored(APPEARANCE_KEY, value); };
  const startupChecked = useRef(false);
  const chooseStartup = (enabled: boolean) => {
    setRestoreCeo(enabled);
    setStored(CEO_STARTUP_KEY, enabled ? "on" : "off");
  };
  const [layoutMenu, setLayoutMenu] = useState(false);
  const [viewCount, setViewCount] = useState(0);
  const [pendingOpen, setPendingOpen] = useState<{
    project: string;
    kind: PaneKind;
    reference?: string;
  } | null>(null);
  const phone = usePhone();
  const project =
    projects.find((project) => project.id === projectId) || projects[0];
  const recentChats = chats
    .filter(chat => chat.id !== ceoBinding?.chat_id && !!projectForChat(chat, projects))
    .slice()
    .sort((a,b) => b.updated_at_ms-a.updated_at_ms || a.id.localeCompare(b.id));
  useEffect(() => {
    navigation.current = (id, kind, reference) => {
      setProjectId(id);
      setStored(PROJECT_SELECTION_KEY, id);
      setPendingOpen({ project: id, kind, reference });
      setMobileSidebar(false);
      refresh();
    };
    return () => {
      navigation.current = null;
    };
  }, [navigation, refresh]);
  useEffect(() => {
    if (
      pendingOpen &&
      project?.id === pendingOpen.project &&
      commands.current
    ) {
      commands.current.open(pendingOpen.kind, pendingOpen.reference);
      setPendingOpen(null);
    }
  }, [pendingOpen, project, commands]);
  useEffect(() => {
    if (!connected || !project || startupChecked.current) return;
    if (!restoreCeo) { startupChecked.current = true; return; }
    const controller = new AbortController();
    void api.ceo(controller.signal).then(binding => {
      if (controller.signal.aborted || startupChecked.current) return;
      startupChecked.current = true;
      if (binding && projects.some(item => item.id === binding.project_id))
        navigation.current?.(binding.project_id, "chat", binding.chat_id);
    }).catch(() => { /* Never infer a missing CEO from a failed request. */ });
    return () => controller.abort();
  }, [api, connected, project?.id, projects, restoreCeo, navigation]);
  useEffect(() => {
    if (!projectId && projects[0]) {
      setProjectId(projects[0].id);
      setStored(PROJECT_SELECTION_KEY, projects[0].id);
    }
  }, [projectId, projects]);
  useEffect(() => {
    if (!layoutMenu) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setLayoutMenu(false);
      }
    };
    window.addEventListener("keydown", close);
    return () => window.removeEventListener("keydown", close);
  }, [layoutMenu]);
  const openCeo = () => {
    startupChecked.current = true;
    setMobileSidebar(false);
    void api.ceo().then(binding => {
      if (binding && projects.some(item => item.id === binding.project_id)) {
        if (binding.project_id === project?.id) commands.current?.open("chat", binding.chat_id);
        else navigation.current?.(binding.project_id, "chat", binding.chat_id);
      } else open("ceo");
    }).catch(() => open("ceo"));
  };
  const selectProject = (id: string) => {
    startupChecked.current = true;
    setProjectId(id);
    setStored(PROJECT_SELECTION_KEY, id);
    setMobileSidebar(false);
  };
  return (
    <div
      className={`app-shell ${sidebar ? "with-sidebar" : "sidebar-collapsed"} ${mobileSidebar ? "mobile-sidebar-open" : ""}`}
    >
      <aside className="sidebar" aria-label="Project navigation">
        <div className="brand">
          <GoblinMark />
          <strong>Goblins</strong>
          <span>V2</span>
          <IconButton
            icon="close"
            title="Close project navigation"
            onClick={() => setMobileSidebar(false)}
          />
        </div>
        <button
          className="sidebar-new-chat"
          disabled={!project}
          onClick={() => {
            open("chat");
            setMobileSidebar(false);
          }}
        >
          <Icon name="edit" />
          New chat
          <Icon name="plus" />
        </button>
        <button className="sidebar-new-chat" disabled={!project} onClick={openCeo}><PixelGoblin role="ceo" /> CEO</button>
        <button className="sidebar-new-chat" disabled={!project} onClick={() => { open("crew"); setMobileSidebar(false); }}><Icon name="stacked" /> Live crew</button>
        <button
          className="sidebar-new-chat sidebar-command-center"
          disabled={!project}
          onClick={() => {
            open("command-center");
            setMobileSidebar(false);
          }}
        >
          <Icon name="command-center" />
          Command Center
        </button>
        <div className="sidebar-section-heading">
          <span>Conversations</span>
          <IconButton
            icon="plus"
            title="New conversation"
            disabled={!project}
            onClick={() => {
              open("chat");
              setMobileSidebar(false);
            }}
          />
        </div>
        <nav className="recent-chats">
          {recentChats.map((chat) => (
            <button
              key={chat.id}
              title={chat.title || chat.id}
              onClick={() => {
                const scope=projectForChat(chat,projects);
                if(!scope)return;
                if(scope.id===project?.id)open("chat",chat.id);
                else navigation.current?.(scope.id,"chat",chat.id);
                setMobileSidebar(false);
              }}
            >
              <PixelGoblin role={roleForChat(chat.id, ceoBinding, taskRecords)} activity={sessionActivity(chat, connected && crewFresh)} />
              <span className="sidebar-chat-copy"><strong>{chat.title || "Untitled conversation"}</strong><small>{projectForChat(chat,projects)?.name}</small></span>
              {connected && crewFresh && activeTurn(chat) && <span className="activity-dot" title={sessionActivity(chat,true)} />}
            </button>
          ))}
          {!recentChats.length && <p className="muted small sidebar-note">No recent conversations.</p>}
        </nav>
        <details className="sidebar-project-settings">
          <summary><Icon name="folder" /> Projects</summary>
        <div className="sidebar-section-heading">
          <span>Project folders</span>
          <IconButton
            icon="plus"
            title="Add project"
            onClick={() => setRegister(true)}
          />
        </div>
        <nav className="project-list">
          {projects.map((item) => (
            <button
              title={item.cwd}
              key={item.id}
              className={project?.id === item.id ? "selected" : ""}
              onClick={() => selectProject(item.id)}
            >
              <Icon name="folder" />
              <span>{item.name}</span>
              {project?.id === item.id && <span className="project-current" />}
            </button>
          ))}
          {!projects.length && (
            <p className="muted small sidebar-note">
              Add a local project to begin.
            </p>
          )}
        </nav>
        </details>
        <div className="sidebar-bottom">
          <button onClick={() => { setSettings(true); setMobileSidebar(false); }}><Icon name="settings" /><span>Settings</span></button>
          <button onClick={() => { setWhatsNew(true); setMobileSidebar(false); }}><Icon name="sparkle" /><span>What's New</span></button>
          <button onClick={() => { setHelp(true); setMobileSidebar(false); }}>
            <Icon name="question" />
            <span>Help &amp; setup</span>
          </button>
          <button
            disabled={!project}
            onClick={() => {
              open("connections");
              setMobileSidebar(false);
            }}
          >
            <Icon name="plug" />
            <span>Connections</span>
          </button>
          <button
            disabled={!project}
            onClick={() => {
              open("resources");
              setMobileSidebar(false);
            }}
          >
            <Icon name="drive" />
            <span>
              {resources
                ? `${resources.active_jobs} active · ${resources.queued_jobs} queued`
                : "Resources"}
            </span>
          </button>
          <div className="sidebar-capacity">
            <span>
              {resources
                ? `${bytes(resources.budget.memory_reserved_bytes)} reserved`
                : "Waiting for controller"}
            </span>
            <span
              className={`connection-status ${connected ? "online" : ""}`}
              title={
                connected ? "Controller connected" : "Controller unavailable"
              }
            />
          </div>
        </div>
      </aside>
      {mobileSidebar && (
        <button
          className="sidebar-scrim"
          aria-label="Close navigation overlay"
          onClick={() => setMobileSidebar(false)}
        />
      )}
      <main className="home-main">
        <header className="workspace-header">
          <IconButton
            icon="menu"
            title="Toggle project navigation"
            onClick={() =>
              phone
                ? setMobileSidebar((value) => !value)
                : setSidebar((value) => !value)
            }
          />
          {(!sidebar || phone) && <button type="button" className="icon-button header-ceo" aria-label="Open CEO" title="Open CEO" disabled={!project} onClick={openCeo}><PixelGoblin role="ceo"/></button>}
          <div className="workspace-breadcrumb">
            <span className="workspace-home-label">Home</span>
            <span className="breadcrumb-separator">·</span>
            <strong title={project?.cwd}>{project?.name || "Workspace"}</strong>
          </div>
          <span className="toolbar-spacer" />
          <div
            className={`controller-indicator ${connected ? "online" : ""}`}
            role="status"
          >
            <span />
            {connected ? "Connected" : "Disconnected"}
          </div>
          {(!sidebar || phone) && <>
            <IconButton icon="stacked" title="Open live crew" disabled={!project} onClick={()=>open("crew")}/>
            <IconButton icon="command-center" title="Open Command Center" disabled={!project} onClick={()=>open("command-center")}/>
          </>}
          <button
            className="add-tile"
            aria-label="Add tile"
            onClick={() => {
              setLayoutMenu(false);
              commands.current?.open("picker", undefined, "tab");
            }}
            disabled={!project || viewCount >= MAX_VIEWS}
          >
            <Icon name="plus" />
            <span>Add tile</span>
          </button>
          <div className="header-menu-anchor layout-menu-anchor">
            <IconButton
              icon="arrange"
              title="Workspace layout"
              disabled={!project}
              onClick={() => {
                setLayoutMenu((old) => !old);
              }}
            />
            {layoutMenu && (
              <>
                <button
                  className="menu-scrim"
                  aria-label="Close layout menu"
                  tabIndex={-1}
                  onClick={() => setLayoutMenu(false)}
                />
                <div className="layout-menu" role="menu">
                  {!phone && (["right", "below"] as const).map((placement) => (
                    <button key={placement} role="menuitem" disabled={viewCount >= MAX_VIEWS}
                      onClick={() => {
                        commands.current?.open("picker", undefined, placement);
                        setLayoutMenu(false);
                      }}>
                      {placement === "right" ? "New tile to the right" : "New tile below"}
                    </button>
                  ))}
                  <button
                    role="menuitem"
                    onClick={() => {
                      commands.current?.split("right");
                      setLayoutMenu(false);
                    }}
                  >
                    Move active tab to right split
                  </button>
                  <button
                    role="menuitem"
                    onClick={() => {
                      commands.current?.split("below");
                      setLayoutMenu(false);
                    }}
                  >
                    Move active tab to lower split
                  </button>
                  <button
                    role="menuitem"
                    onClick={() => {
                      if (
                        window.confirm(
                          "Reset this project's view layout? Running jobs and conversations stay available.",
                        )
                      )
                        commands.current?.reset();
                      setLayoutMenu(false);
                    }}
                  >
                    Reset project layout
                  </button>
                </div>
              </>
            )}
          </div>
        </header>
        {error && (
          <div className="connection-banner" role="alert">
            <Icon name="warning" />
            <span>{error}</span>
            <button onClick={refresh}>Retry connection</button>
          </div>
        )}
        {previewReloadRequired && (
          <div className="connection-banner">
            <Icon name="screen" />
            <span>
              Preview connections changed. Reload Home to update browser access.
            </span>
            <button onClick={() => window.location.reload()}>
              Reload Home
            </button>
          </div>
        )}
        {project ? (
          <DockWorkspace
            key={project.id}
            project={project}
            commands={commands}
            phone={phone}
            onViewCount={setViewCount}
          />
        ) : (
          <div className="first-project">
            <GoblinWelcome />
            <h1>Open a project</h1>
            <p>Choose a folder on the machine running Goblins.</p>
            <button
              className="primary"
              onClick={() => setRegister(true)}
              disabled={!connected}
            >
              <Icon name="plus" />
              Add project
            </button>
            <button onClick={() => setHelp(true)}><Icon name="question" /> Help &amp; setup</button>
          </div>
        )}
        <footer className="workspace-status">
          <span title={project?.cwd}>
            {project?.cwd || "No project selected"}
          </span>
          <span className="toolbar-spacer" />
          <span>Herdr Core</span>
          <span>
            {resources
              ? `${resources.active_jobs} active · ${resources.queued_jobs} queued`
              : "No measurements"}
          </span>
        </footer>
      </main>
      {settings && <SettingsPanel close={() => setSettings(false)} restoreCeo={restoreCeo} onRestoreCeo={chooseStartup} appearance={appearance} onAppearance={chooseAppearance} navigate={kind => open(kind)} help={() => setHelp(true)} />}
      {whatsNew && <WhatsNewDialog close={() => setWhatsNew(false)} />}
      {help && <SetupHelp close={() => setHelp(false)} addProject={() => setRegister(true)} connections={() => open("connections")} ceo={() => open("ceo")} />}
      {register && (
        <RegisterProject
          close={() => setRegister(false)}
          selected={selectProject}
        />
      )}
    </div>
  );
}

function RegisterProject({
  close,
  selected,
}: {
  close: () => void;
  selected: (id: string) => void;
}) {
  const { api, refresh } = useWorkspace();
  const [name, setName] = useState("");
  const [cwd, setCwd] = useState("");
  const [id] = useState(() => uniqueId("project"));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const submit = async () => {
    setBusy(true);
    setError("");
    try {
      await api.registerProject({ id, name: name.trim(), cwd: cwd.trim() });
      refresh();
      selected(id);
      close();
    } catch (error) {
      setError(message(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="modal-backdrop">
      <section
        role="dialog"
        aria-modal="true"
        aria-labelledby="project-dialog-title"
        className="project-dialog"
      >
        <header>
          <h2 id="project-dialog-title">Add project</h2>
          <IconButton icon="close" title="Close project form" onClick={close} />
        </header>
        <form
          className="compact-form"
          onSubmit={(event) => {
            event.preventDefault();
            void submit();
          }}
        >
          <label>
            Name
            <input
              autoFocus
              required
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="My project"
            />
          </label>
          <label>
            Project directory
            <input
              required
              value={cwd}
              onChange={(event) => setCwd(event.target.value)}
              placeholder="/home/me/projects/my-project"
            />
          </label>
          <p className="muted small">
            Use an existing folder on the Goblins host.
          </p>
          <ErrorText>{error}</ErrorText>
          <div className="inline-actions">
            <button type="button" onClick={close}>
              Cancel
            </button>
            <button className="primary" disabled={busy}>
              {busy ? "Adding…" : "Add project"}
            </button>
          </div>
        </form>
      </section>
    </div>
  );
}

function Pane({
  node,
  project,
  perform,
}: {
  node: TabNode;
  project: Project;
  perform: (action: Action) => void;
}) {
  const view = node.getConfig() as ViewConfig;
  const props: PaneProps = {
    view,
    project,
    bind: (reference, name) =>
      perform(
        Actions.updateNodeAttributes(node.getId(), {
          config: { ...view, reference_id: reference || undefined },
          ...(name
            ? { name: name.length > 36 ? `${name.slice(0, 35)}…` : name }
            : {}),
        }),
      ),
  };
  if (view.kind === "picker") return (
    <TilePicker projectId={project.id} select={(kind, reference, title) => perform(Actions.updateNodeAttributes(node.getId(), selectTool(view, kind, reference, title)))} />
  );
  if (view.kind === "ceo") return <CeoPane />;
  if (view.kind === "crew") return <CrewPane />;
  if (view.kind === "command-center") return <CommandCenterPane />;
  if (view.kind === "tasks") return <section className="pane scroll-pane" aria-label="Tasks"><TaskBoard {...props} /></section>;
  if (view.kind === "chat") return <ChatPane {...props} />;
  if (view.kind === "terminal") return <TerminalPane {...props} />;
  if (view.kind === "browser") return <BrowserPane {...props} />;
  if (view.kind === "board") return <BoardPane {...props} />;
  if (view.kind === "resources") return <ResourcesPane />;
  if (view.kind === "quick-connect") return <QuickConnectPane key={project.id} {...props} />;
  if (view.kind === "connections") return view.reference_id ? (
    <section className="pane scroll-pane" aria-label="Tool approval"><ApprovalList projectId={project.id} operationId={view.reference_id} /></section>
  ) : <ConnectionsPane {...props} />;
  if (view.kind === "context") return <ContextPane {...props} />;
  if (view.kind === "files") return <FilesPane {...props} />;
  if (view.kind === "review") return <ReviewPane {...props} />;
  if (view.kind === "changes") return <ChangesPane {...props} />;
  if (view.kind === "verification") return <VerificationPane {...props} />;
  return null;
}

function DockWorkspace({
  project,
  commands,
  phone,
  onViewCount,
}: {
  project: Project;
  commands: RefObject<WorkspaceCommands | null>;
  phone: boolean;
  onViewCount: (count: number) => void;
}) {
  const { notify, chats, ceoBinding, taskRecords, crewFresh, connected } = useWorkspace();
  const firstCeo = restoreCeoPreference() && crewFresh && ceoBinding?.project_id === project.id && chats.some(chat => chat.id === ceoBinding.chat_id && chat.cwd === project.cwd) ? ceoBinding.chat_id : undefined;
  const [model, setModel] = useState(() =>
    Model.fromJson(
      readLayout(getStored(layoutKey(project.id)), project.id) ||
        defaultLayout(project.id, firstCeo),
    ),
  );
  const [, setRevision] = useState(0);
  const [focused, setFocused] = useState(
    () =>
      model.getActiveTabset()?.getSelectedNode()?.getId() ||
      tabs(model)[0]?.getId() ||
      "",
  );
  const persist = useCallback(() => {
    setStored(layoutKey(project.id), serializeLayout(model.toJson()));
    setRevision((value) => value + 1);
    onViewCount(tabs(model).length);
  }, [model, project.id, onViewCount]);
  const perform = useCallback(
    (action: Action) => {
      model.doAction(action);
      persist();
    },
    [model, persist],
  );
  useEffect(() => {
    persist();
  }, [persist]);
  useEffect(() => {
    const service: WorkspaceCommands = {
      open: (kind, reference, placement = "tab") => {
        const existing =
          (reference || (placement === "context" && kind !== "chat")) &&
          tabs(model).find((node) => {
            const config = node.getConfig() as ViewConfig;
            return config.kind === kind && config.reference_id === reference;
          });
        if (existing) {
          perform(Actions.selectTab(existing.getId()));
          setFocused(existing.getId());
          return;
        }
        if (tabs(model).length >= MAX_VIEWS) {
          notify(
            `Close a view before adding another. This workspace has ${MAX_VIEWS} views.`,
          );
          return;
        }
        const view = newView(kind, project.id, reference);
        const names = new Set(tabs(model).map((node) => node.getName()));
        let suffix = 2;
        while (names.has(view.name || ""))
          view.name = `${PANE_META[kind].title} ${suffix++}`;
        const contextual = placement === "context"
          ? tabs(model).find((node) => node.getConfig().kind === kind)?.getParent()
            || tabs(model).find((node) => kind === "chat"
              ? node.getConfig().kind === "chat"
              : node.getConfig().kind !== "chat")?.getParent()
          : undefined;
        const ceoAnchor = placement === "right" && kind === "chat" && firstCeo
          ? tabs(model).find(node=>node.getConfig().kind==="chat" && node.getConfig().reference_id===firstCeo)?.getParent()
          : undefined;
        const target = ceoAnchor?.getId() || contextual?.getId()
          || model.getActiveTabset()?.getId() || model.getRootRow()?.getId();
        if (!target || !view.id) return;
        perform(
          Actions.addTab(
            view,
            target,
            !phone && (placement === "right" || (placement === "context" && kind !== "chat" && !contextual))
              ? DockLocation.RIGHT
              : !phone && placement === "below"
                ? DockLocation.BOTTOM
                : DockLocation.CENTER,
            -1,
            true,
          ),
        );
        setFocused(view.id);
      },
      split: (placement) => {
        const selected = model.getActiveTabset()?.getSelectedNode();
        const parent = selected?.getParent();
        if (!selected || !parent) return;
        if (parent.getChildren().length < 2) {
          notify(
            "Add another tab to this group, then move the active tab into its own split. You can also add a tile directly into a split.",
          );
          return;
        }
        perform(
          Actions.moveNode(
            selected.getId(),
            parent.getId(),
            placement === "right" ? DockLocation.RIGHT : DockLocation.BOTTOM,
            -1,
            true,
          ),
        );
      },
      reset: () => {
        const fresh = Model.fromJson(defaultLayout(project.id, firstCeo));
        setModel(fresh);
        setFocused(tabs(fresh)[0]?.getId() || "");
      },
    };
    commands.current = service;
    return () => {
      if (commands.current === service) commands.current = null;
    };
  }, [commands, model, notify, perform, phone, project.id, firstCeo]);
  const views = tabs(model);
  const active = views.find((node) => node.getId() === focused) || views[0];
  const factory = (node: TabNode) => (
    <Pane key={`${node.getId()}:${node.getConfig().kind}`} node={node} project={project} perform={perform} />
  );
  return (
    <div
      className={`dock-workspace ${phone ? "phone-workspace" : "desktop-workspace"}`}
      aria-label="Home workspace"
    >
      {phone ? (
        <>
          <div className="mobile-pane-selector">
            <select
              aria-label="Focused workspace pane"
              value={active?.getId() || ""}
              onChange={(event) => {
                setFocused(event.target.value);
                perform(Actions.selectTab(event.target.value));
              }}
            >
              {views.map((node) => (
                <option key={node.getId()} value={node.getId()}>
                  {PANE_META[(node.getConfig() as ViewConfig).kind].title} ·{" "}
                  {node.getName()}
                </option>
              ))}
            </select>
            <span className="muted small">{views.length} views</span>
            {active && (
              <IconButton
                icon="close"
                title="Close focused view"
                onClick={() => perform(Actions.deleteTab(active.getId()))}
              />
            )}
          </div>
          <div className="mobile-pane">
            {active ? (
              factory(active)
            ) : (
              <Empty icon="arrange" title="No open views">
                <p>Add a tile to continue.</p>
              </Empty>
            )}
          </div>
        </>
      ) : (
        <Layout
          model={model}
          factory={factory}
          onModelChange={persist}
          supportsPopout={false}
          realtimeResize
          onRenderTab={(node, values) => {
            const view = node.getConfig() as ViewConfig;
            const chat = view.kind === "chat" ? chats.find(item => item.id === view.reference_id && item.cwd === project.cwd) : undefined;
            values.leading = chat ? <PixelGoblin role={roleForChat(chat.id,ceoBinding,taskRecords)} activity={sessionActivity(chat,connected && crewFresh)} /> : <Icon name={PANE_META[view.kind].icon} />;
          }}
          onTabSetPlaceHolder={() => (
            <Empty icon="arrange" title="Drop a tab here" />
          )}
          icons={{
            close: <Icon name="close" />,
            maximize: <Icon name="maximize" />,
            restore: <Icon name="restore" />,
            more: <Icon name="more" />,
          }}
        />
      )}
    </div>
  );
}
