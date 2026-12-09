import { useMemo, useState } from "react";
import { createBrowserClient } from "../browser-api";
import { Icon } from "../Icon";
import { BrowserLine } from "../ui/browser/browser-line";
import type { Project } from "../workspace-api";
import { statusLine, type BrowserStatus } from "./browser-model";
import { BrowserScreen } from "./browser-screen";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";

export function BrowserView({ tileId, project }: { tileId: string; project: Project }) {
  const { token } = useShell();
  const client = useMemo(() => createBrowserClient(token), [token]);
  const [status, setStatus] = useState<BrowserStatus>({ kind: "opening" });
  const [address, setAddress] = useState("");
  const line = statusLine(status);
  const isAttached = status.kind === "opening" || status.kind === "live";
  const reconnect = () => {
    setAddress("");
    setStatus({ kind: "opening" });
  };

  return (
    <TileFrame tileId={tileId} data-feature="browser" lead={<Icon name="globe" />} name="Browser" detail={<span className="wrap-anywhere">{isAttached && address ? address : project.name}</span>}>
      <div className="flex h-full min-h-0 flex-col">
        {line && <BrowserLine line={line} onReconnect={reconnect} />}
        {isAttached && <BrowserScreen client={client} projectId={project.id} address={address} onStatus={setStatus} onAddress={setAddress} />}
      </div>
    </TileFrame>
  );
}
