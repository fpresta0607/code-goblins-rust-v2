import { useMemo, useState } from "react";
import { createFolderClient, type Folder, type FolderContents } from "../folders-api";
import type { ProjectsView } from "../ui/cards/setup-projects-card";
import { mapLoadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";
import type { PressIntent } from "../operation-press";
import type { Project, WorkspaceClient } from "../workspace-api";
import { recentRepositories, repositories, type FirstRunStep } from "./first-run-cards";

type ProjectFolderSources = {
  token: string;
  api: WorkspaceClient;
  projects: readonly Project[];
  isNeeded: boolean;
  isBusy: boolean;
  failure?: string;
  selectedId: string | null;
  press: (intent: PressIntent<FirstRunStep>, send: (operationId: string) => Promise<void>) => Promise<boolean>;
  refresh: () => void;
  onSelect: (projectId: string) => void;
  onBack: () => void;
  onContinue: () => void;
};

type Shown = ProjectsView["kind"];

const UNUSABLE_NAME = /[\\/<>:"|?*]|^\.|\.$/;

/** Sends one step, and says what did not happen in the card's own words. */
const saying = (words: string, send: (operationId: string) => Promise<unknown>) => async (operationId: string) => {
  try {
    await send(operationId);
  } catch {
    throw new Error(words);
  }
};

/** The projects card: find the folder, browse to another, and make projects of what is in it. */
export function useProjectFolders({ token, api, projects, isNeeded, isBusy, failure, selectedId, press, refresh, onSelect, onBack, onContinue }: ProjectFolderSources): ProjectsView {
  const client = useMemo(() => createFolderClient(token), [token]);
  const [chosenView, setView] = useState<Shown | null>(null);
  const [folder, setFolder] = useState<Folder | null>(null);
  const [browsePath, setBrowsePath] = useState("");
  const [typed, setTyped] = useState("");
  const [ticks, setTicks] = useState<ReadonlySet<string> | null>(null);
  const [newName, setNewName] = useState("");
  const [refused, setRefused] = useState<string>();
  const [pressedIn, setPressedIn] = useState<Shown>();
  const view: Shown = chosenView ?? (projects.length > 0 ? "choice" : "offer");
  const places = useLoadable(isNeeded ? client.places : null, "places");
  const browsed = useLoadable(isNeeded && view === "browse" ? (signal) => client.contents(browsePath, signal) : null, `browse ${browsePath}`);
  const opened = useLoadable(isNeeded && view === "repositories" && folder ? (signal) => client.contents(folder.path, signal) : null, `folder ${folder?.path}`);
  const added = new Set(projects.map((project) => project.cwd));
  const found = mapLoadable(opened.state, (contents) => repositories(contents.folders));
  const unadded = mapLoadable(found, (rows) => rows.filter((row) => !added.has(row.path)));
  const rows = unadded.status === "ready" ? unadded.data : [];
  const ticked = ticks ?? new Set(recentRepositories(rows, Date.now()));
  const shownFailure = refused ?? (pressedIn === view ? failure : undefined);

  const show = (next: Shown) => {
    setRefused(undefined);
    setPressedIn(undefined);
    setView(next);
  };
  const send = (key: string, words: string, work: (operationId: string) => Promise<unknown>) => {
    setRefused(undefined);
    setPressedIn(view);
    return press({ key, scope: "projects" }, saying(words, work));
  };
  const use = (next: Folder) => {
    setFolder(next);
    setTicks(null);
    setNewName("");
    show("repositories");
  };
  const open = (path: string) => {
    setBrowsePath(path);
    if (path !== typed) setTyped("");
  };
  const choose = () => {
    const known = places.state.status === "ready" ? places.state.data : null;
    open(folder?.path ?? known?.suggested?.path ?? known?.shortcuts[0]?.path ?? "~");
    show("browse");
  };
  const register = (name: string, cwd: string, onAdded: (projectId: string) => void = () => {}) =>
    send(`folder:${cwd}`, `Could not add ${name}`, async (projectId) => {
      await api.registerProject({ id: projectId, name, cwd });
      onAdded(projectId);
    });
  const chooseProject = (projectId: string) => {
    onSelect(projectId);
    show("choice");
  };

  const add = async () => {
    // The ticks are held as they are, so adding one never changes which others go with it.
    setTicks(ticked);
    const added: string[] = [];
    for (const row of rows.filter((candidate) => ticked.has(candidate.path))) {
      const isAdded = await register(row.name, row.path, (projectId) => {
        added.push(projectId);
        refresh();
      });
      if (!isAdded) return;
    }
    if (added.length > 0) chooseProject(added[0]);
  };
  const start = async (contents: FolderContents) => {
    const name = newName.trim();
    if (!name) return;
    if (UNUSABLE_NAME.test(name)) return setRefused("That name cannot be used");
    if (contents.folders.some((entry) => entry.name.toLowerCase() === name.toLowerCase())) return setRefused(`${name} is already there`);
    let made: Folder | undefined;
    const isMade = await send(`start:${contents.folder.path}/${name}`, `Could not create ${name}`, async () => {
      made = await client.start(contents.folder.path, name);
    });
    if (!isMade || !made) return;
    await register(name, made.path, (projectId) => {
      refresh();
      chooseProject(projectId);
    });
    opened.reload();
  };

  if (view === "browse") {
    return {
      kind: "browse",
      contents: browsed.state,
      shortcuts: places.state.status === "ready" ? places.state.data.shortcuts : [],
      typed,
      failure: shownFailure,
      onTypedChange: setTyped,
      onOpen: open,
      onUse: (contents) => use(contents.folder),
      onBack: () => show(folder ? "repositories" : "offer"),
    };
  }
  if (view === "repositories" && folder) {
    const contents = opened.state.status === "ready" ? opened.state.data : null;
    return {
      kind: "repositories",
      folder,
      repositories: unadded,
      isAllAdded: found.status === "ready" && found.data.length > 0 && rows.length === 0,
      ticked,
      newName,
      isBusy,
      failure: shownFailure,
      onToggle: (path) => {
        const next = new Set(ticked);
        if (!next.delete(path)) next.add(path);
        setTicks(next);
      },
      onNewNameChange: (name) => {
        setNewName(name);
        setRefused(undefined);
      },
      onAdd: () => void add(),
      onStart: () => contents && !isBusy && void start(contents),
      onDone: () => show("choice"),
      onChoose: choose,
      onRetry: opened.reload,
      onBack: () => show("offer"),
    };
  }
  if (view === "choice") {
    return {
      kind: "choice",
      projects: projects.map((project) => ({ id: project.id, name: project.name })),
      selectedId,
      failure: shownFailure,
      onSelect,
      onAddMore: () => show(folder ? "repositories" : "offer"),
      onBack,
      onContinue,
    };
  }
  return {
    kind: "offer",
    places: places.state,
    isBusy,
    failure: shownFailure,
    onYes: () => {
      if (places.state.status === "ready" && places.state.data.suggested) use(places.state.data.suggested);
    },
    onChoose: choose,
    onCreate: () =>
      void send("create-projects", "Could not create the folder", async () => {
        use(await client.createDefault());
        places.reload();
      }),
    onRetry: places.reload,
    onBack: projects.length > 0 ? () => show("choice") : onBack,
  };
}
