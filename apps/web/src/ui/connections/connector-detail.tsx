import { AccountLine } from "../cards/account-line";
import { FactList } from "../cards/fact-list";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { ConnectionMark } from "./connection-mark";
import type { CallView, ConnectorView } from "./connection-types";

type ConnectorDetailProps = {
  connector: ConnectorView;
  onOpenWaiting: () => void;
};

export function ConnectorDetail({ connector, onOpenWaiting }: ConnectorDetailProps) {
  const callLine = (call: CallView) => (
    <AccountLine key={call.id} lead={null} name={call.tool} detail={call.detail} onSelect={call.state === "waiting" ? onOpenWaiting : undefined}>
      <ConnectionMark state={call.state} />
    </AccountLine>
  );
  return (
    <div data-feature="connection-detail" className="grid gap-4 pb-4 pl-8">
      <FactList facts={connector.facts} />
      <ListGroup label="Tools">
        {connector.tools.length === 0 ? (
          <StateLine kind="note" text="No tools allowed" />
        ) : (
          connector.tools.map((tool) => (
            <p key={tool} className="font-mono text-xs leading-relaxed wrap-anywhere">
              {tool}
            </p>
          ))
        )}
      </ListGroup>
      <ListGroup label="Approvals">{connector.calls.length === 0 ? <StateLine kind="note" text="No calls yet" /> : connector.calls.map(callLine)}</ListGroup>
    </div>
  );
}
