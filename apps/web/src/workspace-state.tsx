import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { ApiError, type Overview, type Session, type Workflow } from "./client";
import {
  createWorkspaceClient,
  type Catalog,
  type Chat,
  type CeoBinding,
  type TaskRecord,
  type Project,
  type WorkspaceClient,
} from "./workspace-api";
import type { PaneKind } from "./workspace-layout";

export const message = (error: unknown) =>
  error instanceof Error ? error.message : String(error);
export const uniqueId = (prefix: string) => `${prefix}-${crypto.randomUUID()}`;
export const activeTurn = (chat?: Chat | null) =>
  chat?.turns.find((turn) =>
    ["queued", "running", "cancelling", "uncertain"].includes(turn.state),
  );

interface WorkspaceState {
  api: WorkspaceClient;
  projects: Project[];
  sessions: Session[];
  workflows: Workflow[];
  chats: Chat[];
  ceoBinding: CeoBinding | null;
  isCeoFresh: boolean;
  taskRecords: TaskRecord[];
  crewFresh: boolean;
  catalog: Catalog | null;
  resources: Overview | null;
  connected: boolean;
  error: string;
  previewReloadRequired: boolean;
  refresh: () => void;
  notify: (text: string) => void;
  operation: (scope: string, payload: unknown) => string;
  completeOperation: (scope: string) => void;
  drafts: Record<string, Record<string, unknown>>;
  updateDraft: (view: string, patch: Record<string, unknown>) => void;
  open: (kind: PaneKind, reference?: string) => void;
  openProject: (project: string, kind: PaneKind, reference?: string) => void;
}
const Runtime = createContext<WorkspaceState | null>(null);
export function useWorkspace() {
  const value = useContext(Runtime);
  if (!value) throw new Error("Workspace provider is missing");
  return value;
}

export function WorkspaceProvider({
  children,
  onOpen,
  onProject,
}: {
  children: ReactNode;
  onOpen: (kind: PaneKind, reference?: string) => void;
  onProject: (project: string, kind: PaneKind, reference?: string) => void;
}) {
  const token =
    document.querySelector<HTMLMetaElement>('meta[name="goblins-instance"]')
      ?.content || "";
  const api = useMemo(() => createWorkspaceClient(token), [token]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [sessions, setSessions] = useState<Session[]>([]);
  const [workflows, setWorkflows] = useState<Workflow[]>([]);
  const [chats, setChats] = useState<Chat[]>([]);
  const [ceoBinding, setCeoBinding] = useState<CeoBinding | null>(null);
  const [isCeoFresh, setCeoFresh] = useState(false);
  const [taskRecords, setTaskRecords] = useState<TaskRecord[]>([]);
  const [crewFresh, setCrewFresh] = useState(false);
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const initialPreviewOrigins = useRef<string | null>(null);
  const previewOrigins = (value: Catalog | null) =>
    JSON.stringify(
      (value?.document.browsers || [])
        .filter(
          (profile) =>
            profile.enabled &&
            profile.kind === "preview" &&
            typeof profile.url === "string",
        )
        .map((profile) => {
          try {
            return new URL(String(profile.url)).origin;
          } catch {
            return "";
          }
        })
        .filter(Boolean)
        .sort(),
    );
  const [resources, setResources] = useState<Overview | null>(null);
  const [connected, setConnected] = useState(false);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  const [notice, setNotice] = useState("");
  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(""), 6000);
    return () => clearTimeout(timer);
  }, [notice]);
  const [drafts, setDrafts] = useState<Record<string, Record<string, unknown>>>(
    {},
  );
  const intents = useRef(new Map<string, { payload: string; id: string }>());
  const refresh = useCallback(() => setRevision((value) => value + 1), []);
  const updateDraft = useCallback(
    (view: string, patch: Record<string, unknown>) =>
      setDrafts((values) => ({
        ...values,
        [view]: { ...values[view], ...patch },
      })),
    [],
  );
  const operation = useCallback((scope: string, payload: unknown) => {
    const text = JSON.stringify(payload);
    const existing = intents.current.get(scope);
    if (existing?.payload === text) return existing.id;
    const id = uniqueId("operation");
    intents.current.set(scope, { payload: text, id });
    return id;
  }, []);
  const completeOperation = useCallback((scope: string) => {
    intents.current.delete(scope);
  }, []);
  useEffect(() => {
    if (!token) {
      setError("Open Home from the address printed by goblinsd.");
      return;
    }
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      const results = await Promise.allSettled([
        api.projects(controller.signal),
        api.sessions(controller.signal),
        api.workflows(controller.signal),
        api.chats(controller.signal),
        api.catalog(controller.signal),
        api.resources(controller.signal),
        api.ceo(controller.signal),
        api.tasks(controller.signal),
      ]);
      if (controller.signal.aborted) return;
      if (
        results[4].status === "fulfilled" &&
        initialPreviewOrigins.current === null
      )
        initialPreviewOrigins.current = previewOrigins(results[4].value);
      const setters = [
        setProjects,
        setSessions,
        setWorkflows,
        setChats,
        setCatalog,
        setResources,
        setCeoBinding,
        setTaskRecords,
      ];
      results.forEach((result, index) => {
        if (result.status === "fulfilled")
          (setters[index] as (value: unknown) => void)(result.value);
      });
      setCeoFresh(results[6].status === "fulfilled");
      setCrewFresh([3, 6, 7].every(index => results[index].status === "fulfilled"));
      const failed = results.slice(0, 6).find((result) => result.status === "rejected");
      const unavailable = failed?.status === "rejected" ? failed.reason : null;
      setConnected(
        results[0].status === "fulfilled" && results[1].status === "fulfilled",
      );
      setError(
        unavailable
          ? unavailable instanceof ApiError && unavailable.status === 403
            ? "The controller restarted. Reload Home to reconnect."
            : message(unavailable)
          : "",
      );
      timer = setTimeout(() => void poll(), 2500);
    };
    void poll();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [api, token, revision]);
  const value = {
    api,
    projects,
    sessions,
    workflows,
    chats,
    ceoBinding,
    isCeoFresh,
    taskRecords,
    crewFresh,
    catalog,
    resources,
    connected,
    error,
    previewReloadRequired:
      initialPreviewOrigins.current !== null &&
      initialPreviewOrigins.current !== previewOrigins(catalog),
    refresh,
    notify: setNotice,
    operation,
    completeOperation,
    drafts,
    updateDraft,
    open: onOpen,
    openProject: onProject,
  };
  return (
    <Runtime.Provider value={value}>
      {children}
      {notice && (
        <div className="toast" role="status">
          <span>{notice}</span>
          <button
            aria-label="Dismiss notification"
            onClick={() => setNotice("")}
          >
            ×
          </button>
        </div>
      )}
    </Runtime.Provider>
  );
}

/** Polls only this pane's read API. Unmounting cancels observation, never runtime work. */
export function useRemote<T>(
  key: string,
  load: (signal: AbortSignal) => Promise<T>,
  interval = 0,
) {
  const loader = useRef(load);
  loader.current = load;
  const [value, setValue] = useState<T | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [revision, setRevision] = useState(0);
  useEffect(() => {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    setValue(null);
    setLoading(true);
    setError("");
    const update = async () => {
      try {
        const result = await loader.current(controller.signal);
        if (!controller.signal.aborted) {
          setValue(result);
          setError("");
        }
      } catch (error) {
        if (!controller.signal.aborted) setError(message(error));
      } finally {
        if (!controller.signal.aborted) {
          setLoading(false);
          if (interval) timer = setTimeout(() => void update(), interval);
        }
      }
    };
    void update();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [key, interval, revision]);
  return {
    value,
    error,
    loading,
    refresh: () => setRevision((value) => value + 1),
  };
}

export function useViewState<T extends Record<string, unknown>>(
  view: string,
  initial: T,
): [T, (patch: Partial<T>) => void] {
  const { drafts, updateDraft } = useWorkspace();
  const defaults = useRef(initial);
  useEffect(() => {
    if (!(view in drafts)) updateDraft(view, defaults.current);
  }, [view, drafts, updateDraft]);
  return [
    { ...defaults.current, ...drafts[view] } as T,
    (patch) => updateDraft(view, patch),
  ];
}
