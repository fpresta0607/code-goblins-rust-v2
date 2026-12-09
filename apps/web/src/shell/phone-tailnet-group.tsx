import { Fragment } from "react";
import type { PhoneListener } from "../phone-api";
import { PHONE_HELP } from "../ui/help/help-content";
import { ListGroup } from "../ui/list-group";
import { serveCommand } from "./phone-model";

export function PhoneTailnetGroup({ listener }: { listener: PhoneListener }) {
  return (
    <ListGroup label="Tailnet">
      <p className="text-muted">{PHONE_HELP.tailnet}</p>
      <code className="rounded-control bg-sunk px-3 py-2 font-mono text-sm wrap-anywhere">
        {serveCommand(listener)
          .split(" ")
          .map((word, index) => (
            <Fragment key={index}>
              {index > 0 && " "}
              <span className="whitespace-nowrap">{word}</span>
            </Fragment>
          ))}
      </code>
    </ListGroup>
  );
}
