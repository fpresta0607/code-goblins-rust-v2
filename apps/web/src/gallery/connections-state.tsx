import { useState } from "react";
import type { ConnectorView } from "../ui/connections/connection-types";
import { ConnectionsPanel } from "../ui/connections/connections-panel";
import type { Loadable } from "../ui/loadable";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

type ConnectionsStateProps = {
  detail: string;
  connectors: Loadable<readonly ConnectorView[]>;
  initialOpenId?: string;
  failure?: string;
};

export function ConnectionsState({ detail, connectors, initialOpenId, failure }: ConnectionsStateProps) {
  const [openId, setOpenId] = useState<string | null>(initialOpenId ?? null);
  return (
    <StateTile isBare icon="plug" name="Connections" detail={detail}>
      <ConnectionsPanel connectors={connectors} openId={openId} failure={failure} steps={{ "classic-workspace": noop }} onToggle={(id) => setOpenId(id === openId ? null : id)} onRetry={noop} onOpenWaiting={noop} />
    </StateTile>
  );
}
