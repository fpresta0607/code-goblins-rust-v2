import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import type { BrowserLineView } from "./browser-types";

type BrowserLineProps = {
  line: BrowserLineView;
  onReconnect: () => void;
};

export function BrowserLine({ line, onReconnect }: BrowserLineProps) {
  return (
    <div className="flex flex-none items-center gap-2 px-4 pt-2">
      <div className="min-w-0 flex-1">{line.kind === "loading" ? <StateLine kind="loading" /> : <StateLine kind={line.kind} text={line.text} />}</div>
      {line.kind !== "loading" && line.canReconnect && <TextButton onClick={onReconnect}>Reconnect</TextButton>}
    </div>
  );
}
