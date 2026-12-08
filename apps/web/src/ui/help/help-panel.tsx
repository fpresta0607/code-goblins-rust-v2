import { useState } from "react";
import { Icon } from "../../Icon";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import { PanelBody } from "../panel-body";
import { HELP_KEYS, HELP_STARTS, type HelpKey, type HelpStartId } from "./help-content";
import { KeyHint } from "./key-hint";

type HelpPanelProps = {
  /** Sends the question to the CEO. */
  onAsk: (question: string) => void;
  onStart: (id: HelpStartId) => void;
  /** The shell's own shortcuts, where they differ from the defaults. */
  keys?: readonly HelpKey[];
};

/** The body of the Help tile: a field that asks the CEO, four ways to start, and the keys worth knowing. */
export function HelpPanel({ onAsk, onStart, keys = HELP_KEYS }: HelpPanelProps) {
  const [question, setQuestion] = useState("");
  return (
    <PanelBody>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          const asked = question.trim();
          if (!asked) return;
          onAsk(asked);
          setQuestion("");
        }}
        className="mb-2 flex items-center gap-3 rounded-surface border-2 border-edge px-4 py-3 text-md text-muted"
      >
        <Icon name="search" className="flex-none" />
        <input
          aria-label="Ask the CEO"
          placeholder="Ask how anything works"
          value={question}
          onChange={(event) => setQuestion(event.target.value)}
          className="min-w-0 flex-1 text-text placeholder:text-muted"
        />
      </form>
      <ListGroup label="Start here">
        {HELP_STARTS.map((start) => (
          <AccountLine
            key={start.id}
            lead={<Icon name={start.icon} className="mx-1 size-icon-lg text-muted" />}
            name={start.name}
            detail={start.detail}
            onSelect={() => onStart(start.id)}
          />
        ))}
      </ListGroup>
      <ListGroup label="Keys">
        <ul className="grid gap-1">
          {keys.map((hint) => (
            <KeyHint key={hint.label} keys={hint.keys} label={hint.label} />
          ))}
        </ul>
      </ListGroup>
    </PanelBody>
  );
}
