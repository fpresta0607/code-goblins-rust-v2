import { Fragment } from "react";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { ProviderLogo } from "../provider-logo";
import { StateLine } from "../state-line";
import { toolCount } from "../tool-count";
import { ConnectionMark } from "./connection-mark";
import type { ConnectorView } from "./connection-types";
import { ConnectorDetail } from "./connector-detail";

type ConnectionsPanelProps = {
  connectors: Loadable<readonly ConnectorView[]>;
  openId: string | null;
  failure?: string;
  onToggle: (id: string) => void;
  onRetry: () => void;
  onOpenWaiting: () => void;
};

export function ConnectionsPanel({ connectors, openId, failure, onToggle, onRetry, onOpenWaiting }: ConnectionsPanelProps) {
  return (
    <PanelBody>
      <ListGroup label="Connectors">
        <Loaded state={connectors} unavailable="Connectors are not reported yet" onRetry={onRetry}>
          {(list) =>
            list.length === 0 ? (
              <StateLine kind="note" text="No connectors yet" />
            ) : (
              list.map((connector) => {
                const isOpen = connector.id === openId;
                return (
                  <Fragment key={connector.id}>
                    <AccountLine
                      lead={<ProviderLogo provider={connector.id} className="mx-1 size-icon-lg" />}
                      name={connector.name}
                      detail={connector.waitingCount > 0 ? `${toolCount(connector.toolCount)}, ${connector.waitingCount} waiting` : toolCount(connector.toolCount)}
                      isOpen={isOpen}
                      onSelect={() => onToggle(connector.id)}
                    >
                      <ConnectionMark state={connector.state} />
                    </AccountLine>
                    {isOpen && <ConnectorDetail connector={connector} onOpenWaiting={onOpenWaiting} />}
                  </Fragment>
                );
              })
            )
          }
        </Loaded>
        {failure && <StateLine kind="error" text={failure} onRetry={onRetry} />}
      </ListGroup>
      <StateLine kind="note" text="Adding connectors and signing in are not reported yet" />
    </PanelBody>
  );
}
