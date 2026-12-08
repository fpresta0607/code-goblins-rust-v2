import { Icon } from "../../Icon";
import type { Connector } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { ProviderLogo } from "../provider-logo";
import { StateLine } from "../state-line";

function toolCount(connector: Connector): string {
  const count = connector.allowed_tools.length;
  return `${count} ${count === 1 ? "tool" : "tools"}`;
}

/** The connectors every agent is handed, as the catalog holds them. They are set up in their own tile. */
export function ConnectorsSection({ connectors, onRetry }: { connectors: Loadable<readonly Connector[]>; onRetry: () => void }) {
  return (
    <ListGroup label="Connectors">
      <Loaded state={connectors} unavailable="Connectors are not reported yet" onRetry={onRetry}>
        {(list) =>
          list.length === 0 ? (
            <StateLine kind="note" text="No connectors yet" />
          ) : (
            list.map((connector) => (
              <AccountLine key={connector.id} lead={<ProviderLogo provider={connector.id} className="mx-1 size-icon-lg" />} name={connector.label} detail={toolCount(connector)}>
                {connector.enabled ? (
                  <span role="img" aria-label="on" className="text-working">
                    <Icon name="check" />
                  </span>
                ) : (
                  <span className="text-xs text-muted">off</span>
                )}
              </AccountLine>
            ))
          )
        }
      </Loaded>
    </ListGroup>
  );
}
