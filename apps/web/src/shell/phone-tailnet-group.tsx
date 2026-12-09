import { Fragment } from "react";
import type { PhoneListener } from "../phone-api";
import { PHONE_HELP } from "../ui/help/help-content";
import { IconButton } from "../ui/icon-button";
import { ListGroup } from "../ui/list-group";
import { serveCommand } from "./phone-model";
import { useShell } from "./shell-context";

export function PhoneTailnetGroup({ listener }: { listener: PhoneListener }) {
  const { copyText } = useShell();
  const command = serveCommand(listener);
  return (
    <ListGroup label="Tailnet">
      <p className="text-muted">{PHONE_HELP.tailnet}</p>
      <div className="flex items-center gap-2 rounded-control bg-sunk py-1 pr-1 pl-3">
        <code className="min-w-0 flex-1 font-mono text-sm wrap-anywhere">
          {command.split(" ").map((word, index) => (
            <Fragment key={index}>
              {index > 0 && " "}
              <span className="whitespace-nowrap">{word}</span>
            </Fragment>
          ))}
        </code>
        <IconButton
          icon="copy"
          label="Copy command"
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            copyText(command, { x: box.left + box.width / 2, y: box.top });
          }}
        />
      </div>
    </ListGroup>
  );
}
