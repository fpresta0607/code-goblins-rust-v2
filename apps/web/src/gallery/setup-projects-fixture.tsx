import { useState } from "react";
import { SetupProjectsCard, type ProjectsView } from "../ui/cards/setup-projects-card";
import { ready } from "../ui/loadable";
import { SETUP_FOLDER, SETUP_PLACES, SETUP_PROJECTS } from "./card-fixtures";
import { noop } from "./fixtures";

type SetupProjectsFixtureProps = {
  kind?: "found" | "none" | "browse" | "repositories" | "empty" | "choice";
  initialId?: string | null;
  failure?: string;
};

const REPOSITORIES = SETUP_FOLDER.folders.filter((folder) => folder.changed_at_ms !== null);

export function SetupProjectsFixture({ kind = "choice", initialId = null, failure }: SetupProjectsFixtureProps) {
  const [selectedId, setSelectedId] = useState(initialId);
  const [typed, setTyped] = useState("");
  const [newName, setNewName] = useState("");
  const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set(REPOSITORIES.slice(0, 2).map((folder) => folder.path)));
  const view = (): ProjectsView => {
    if (kind === "found" || kind === "none") {
      const places = kind === "found" ? SETUP_PLACES : { ...SETUP_PLACES, suggested: null };
      return { kind: "offer", places: ready(places), isBusy: false, failure, onYes: noop, onChoose: noop, onCreate: noop, onBack: noop };
    }
    if (kind === "browse") {
      return { kind, contents: ready(SETUP_FOLDER), shortcuts: SETUP_PLACES.shortcuts, typed, failure, onTypedChange: setTyped, onOpen: noop, onUse: noop, onBack: noop };
    }
    if (kind === "repositories" || kind === "empty") {
      return {
        kind: "repositories",
        folder: SETUP_FOLDER.folder,
        repositories: ready(kind === "empty" ? [] : REPOSITORIES),
        isAllAdded: false,
        ticked,
        newName,
        isBusy: false,
        failure,
        onToggle: (path) =>
          setTicked((current) => {
            const next = new Set(current);
            if (!next.delete(path)) next.add(path);
            return next;
          }),
        onNewNameChange: setNewName,
        onAdd: noop,
        onStart: noop,
        onDone: noop,
        onChoose: noop,
        onBack: noop,
      };
    }
    return { kind, projects: SETUP_PROJECTS, selectedId, failure, onSelect: setSelectedId, onAddMore: noop, onBack: noop, onContinue: noop };
  };
  return <SetupProjectsCard view={view()} />;
}
