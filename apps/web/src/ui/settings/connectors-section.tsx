import { Icon } from "../../Icon";
import type { Connector } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { emptyPanel, type NextSteps } from "../empty-panels";
import { EmptyState } from "../empty-state";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { ProviderLogo } from "../provider-logo";
import { toolCount } from "../tool-count";

/** The connectors every agent is handed, as the catalog holds them. They are set up in their own tile. */
export function ConnectorsSection({ connectors, steps, onRetry }: { connectors: Loadable<readonly Connector[]>; steps?: NextSteps; onRetry: () => void }) {
  if (connectors.status === "ready" && connectors.data.length === 0) return <EmptyState {...emptyPanel("connectors", steps)} />;
  return (
    <Loaded state={connectors} unavailable="Connectors are not reported yet" onRetry={onRetry}>
      {(list) =>
        list.map((connector) => (
          <AccountLine key={connector.id} lead={<ProviderLogo provider={connector.id} className="mx-1 size-icon-lg" />} name={connector.label} detail={toolCount(connector.allowed_tools.length)}>
            {connector.enabled ? (
              <span role="img" aria-label="on" className="text-working">
                <Icon name="check" />
              </span>
            ) : (
              <span className="text-xs text-muted">off</span>
            )}
          </AccountLine>
        ))
      }
    </Loaded>
  );
}
