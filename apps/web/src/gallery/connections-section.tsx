import { BROWSER_CONNECTOR, CONNECTORS, GITHUB_CONNECTOR, SENTRY_CONNECTOR } from "./connection-fixtures";
import { ConnectionsState } from "./connections-state";
import { GallerySection } from "./gallery-section";
import { StateGrid } from "./state-grid";

const LIST = { status: "ready", data: CONNECTORS } as const;

export function ConnectionsSection() {
  return (
    <GallerySection id="connections" title="Connections">
      <StateGrid title="Connections states">
        <ConnectionsState detail="connectors" connectors={LIST} />
        <ConnectionsState detail="row open" connectors={LIST} initialOpenId={GITHUB_CONNECTOR.id} />
        <ConnectionsState detail="nothing yet" connectors={LIST} initialOpenId={BROWSER_CONNECTOR.id} />
        <ConnectionsState detail="turned off" connectors={{ status: "ready", data: [SENTRY_CONNECTOR] }} initialOpenId={SENTRY_CONNECTOR.id} />
        <ConnectionsState detail="no connectors" connectors={{ status: "ready", data: [] }} />
        <ConnectionsState detail="loading" connectors={{ status: "loading" }} />
        <ConnectionsState detail="error" connectors={{ status: "error", message: "The controller did not answer" }} />
        <ConnectionsState detail="read failed" connectors={LIST} failure="The controller did not answer" />
      </StateGrid>
    </GallerySection>
  );
}
