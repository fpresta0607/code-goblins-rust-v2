import { useMemo, useState } from "react";
import { createBrowserClient } from "../browser-api";
import { Icon } from "../Icon";
import { BrowserLine } from "../ui/browser/browser-line";
import type { Project } from "../workspace-api";
import { statusLine, type BrowserStatus } from "./browser-model";
import { BrowserScreen } from "./browser-screen";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

type BrowserViewProps = {
  tileId: string;
  project: Project;
  openAddress: string | null;
  onOpened: () => void;
};

export function BrowserView({ tileId, project, openAddress, onOpened }: BrowserViewProps) {
  const { token } = useShell();
  const client = useMemo(() => createBrowserClient(token), [token]);
  const [status, setStatus] = useState<BrowserStatus>({ kind: "opening" });
  const line = statusLine(status);
  const isAttached = status.kind === "opening" || status.kind === "live";

  return (
    <TileFrame tileId={tileId} data-feature="browser" lead={<Icon name="globe" />} name="Browser" detail={<span className="wrap-anywhere">{project.name}</span>}>
      <div className="flex h-full min-h-0 flex-col">
        {line && <BrowserLine line={line} onReconnect={() => setStatus({ kind: "opening" })} />}
        {isAttached && <BrowserScreen client={client} projectId={project.id} openAddress={openAddress} onOpened={onOpened} onStatus={setStatus} />}
      </div>
    </TileFrame>
  );
}
