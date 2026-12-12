import type { ReactNode } from "react";
import { AccountLine } from "../cards/account-line";
import { FactList } from "../cards/fact-list";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { ConnectionMark } from "./connection-mark";
import type { CallView, ConnectorView } from "./connection-types";

type ConnectorDetailProps = {
  connector: ConnectorView;
  children?: ReactNode;
  onOpenWaiting: () => void;
};

export function ConnectorDetail({ connector, children, onOpenWaiting }: ConnectorDetailProps) {
  const callLine = (call: CallView) => (
    <AccountLine key={call.id} lead={null} name={call.tool} detail={call.detail} onSelect={call.state === "waiting" ? onOpenWaiting : undefined}>
      <ConnectionMark state={call.state} />
    </AccountLine>
  );
  return (
    <div data-feature="connection-detail" className="grid gap-4 pb-4 pl-8">
      <FactList facts={connector.facts} />
      {children}
      <ListGroup label="Tools">
        {connector.tools.length === 0 ? (
          <StateLine kind="note" text="No tools allowed" />
        ) : (
          connector.tools.map((tool) => (
            <p key={tool} className="leading-relaxed">
              {tool}
            </p>
          ))
        )}
      </ListGroup>
      <ListGroup label="Tool calls">{connector.calls.length === 0 ? <StateLine kind="note" text="No calls yet" /> : connector.calls.map(callLine)}</ListGroup>
    </div>
  );
}
