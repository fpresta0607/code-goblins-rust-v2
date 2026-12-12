import { useMemo, useState } from "react";
import { createConnectionsClient } from "../connections-api";
import { Icon } from "../Icon";
import type { ConnectorView } from "../ui/connections/connection-types";
import { ConnectionsPanel } from "../ui/connections/connections-panel";
import { ConnectorAccounts } from "../ui/connections/connector-accounts";
import { ConnectorImport } from "../ui/connections/connector-import";
import { ready, type Loadable } from "../ui/loadable";
import { TextButton } from "../ui/text-button";
import { usePolled } from "../use-polled";
import { connectorViews } from "./connections-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { POLL_INTERVAL_MS } from "./use-shell-data";

export function ConnectionsTile({ tileId, connectorId }: { tileId: string; connectorId: string | null }) {
  const { token, projects, tiles, openCommandCenter, isPhone } = useShell();
  const [isImporting, setImporting] = useState(false);
  const client = useMemo(() => createConnectionsClient(token), [token]);
  const data = usePolled(async (signal) => {
    const [catalog, calls] = await Promise.all([client.catalog(signal), Promise.all(projects.map((project) => client.calls(project.id, signal)))]);
    return { ...catalog, calls: calls.flat() };
  }, POLL_INTERVAL_MS);

  const selected = data.value?.connectors.find((item) => item.id === connectorId);
  const accounts = !isPhone && selected && (
    <ConnectorAccounts
      key={selected.id}
      client={client}
      server={selected.id}
      projects={projects}
      failure={data.error}
      onRetry={data.refresh}
    />
  );
  const connectors: Loadable<readonly ConnectorView[]> = data.value
    ? ready(connectorViews(data.value.connectors, data.value.signIns, data.value.calls, projects, Date.now()))
    : data.error
      ? { status: "error", message: data.error }
      : { status: "loading" };

  return (
    <TileFrame
      tileId={tileId}
      data-feature="connections"
      lead={<Icon name="plug" />}
      name="Connections"
      action={!isPhone && !isImporting && <TextButton disabled={!projects.length || !data.value || !!data.error} onClick={() => setImporting(true)}>Import</TextButton>}
    >
      {isImporting && !isPhone ? (
        <ConnectorImport
          client={client}
          projects={projects}
          onCancel={() => setImporting(false)}
          onSaved={() => {
            setImporting(false);
            data.refresh();
          }}
        />
      ) : (
        <ConnectionsPanel
          connectors={connectors}
          openId={connectorId}
          accounts={accounts}
          failure={data.value && !accounts ? data.error : ""}
          steps={{
            "classic-workspace": () => {
              window.location.hash = "#legacy";
            },
          }}
          onBack={tiles.backFrom(tileId)}
          onToggle={(id) => tiles.open({ kind: "connections", connectorId: id === connectorId ? null : id }, tileId)}
          onRetry={data.refresh}
          onOpenWaiting={openCommandCenter}
        />
      )}
    </TileFrame>
  );
}
