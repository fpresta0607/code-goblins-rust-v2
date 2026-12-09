import { ResultRow } from "../ui/result-row";
import { fileIcon, projectFile } from "./files-model";
import { useShell } from "./shell-context";
import { StreamNote } from "./stream-note";

type StreamFileProps = { name: string; path: string; projectId: string | null };

export function StreamFile({ name, path, projectId }: StreamFileProps) {
  const { projects, tiles } = useShell();
  const cwd = projects.find((project) => project.id === projectId)?.cwd;
  const inside = cwd === undefined ? null : projectFile(cwd, path);
  if (projectId === null || inside === null) return <StreamNote icon="file" text={name} detail={path} />;
  return (
    <div data-feature="stream-file" className="max-w-measure">
      <ResultRow icon={fileIcon(inside)} title={name} detail={inside} onClick={() => tiles.open({ kind: "files", projectId, path: inside })} />
    </div>
  );
}
