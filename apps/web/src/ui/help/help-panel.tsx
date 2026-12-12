import { useState } from "react";
import { Icon } from "../../Icon";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import { PanelBody } from "../panel-body";
import { ATTACHMENT_HELP, HELP_KEYS, HELP_STARTS, IDEAS, TOUR, type HelpKey, type HelpStartId, type IdeaId } from "./help-content";
import { KeyHint } from "./key-hint";

type HelpPanelProps = {
  /** Sends the question to the CEO. Absent while there is no CEO to ask. */
  onAsk?: (question: string) => void;
  onTour?: () => void;
  onIdea: (id: IdeaId) => void;
  onStart: (id: HelpStartId) => void;
  /** The shell's own shortcuts, where they differ from the defaults. */
  keys?: readonly HelpKey[];
};

export function HelpPanel({ onAsk, onTour, onIdea, onStart, keys = HELP_KEYS }: HelpPanelProps) {
  const [question, setQuestion] = useState("");
  return (
    <PanelBody>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          const asked = question.trim();
          if (!asked || !onAsk) return;
          onAsk(asked);
          setQuestion("");
        }}
        className="mb-2 flex items-center gap-3 rounded-surface border-2 border-edge px-4 py-3 text-md text-muted has-disabled:opacity-50"
      >
        <Icon name="search" className="flex-none" />
        <input
          aria-label="Ask the CEO"
          placeholder="Ask how anything works"
          value={question}
          disabled={!onAsk}
          onChange={(event) => setQuestion(event.target.value)}
          className="min-w-0 flex-1 text-text placeholder:text-muted disabled:cursor-not-allowed"
        />
      </form>
      <ListGroup label="Ideas">
        {onTour && <AccountLine data-feature="help-tour" lead={<Icon name="play" className="mx-1 size-icon-lg text-muted" />} name={TOUR.start} detail={TOUR.detail} onSelect={onTour} />}
        {IDEAS.map((idea) => (
          <AccountLine
            key={idea.id}
            data-feature={`help-idea-${idea.id}`}
            lead={<Icon name={idea.icon} className="mx-1 size-icon-lg text-muted" />}
            name={idea.name}
            detail={idea.detail}
            onSelect={() => onIdea(idea.id)}
          />
        ))}
      </ListGroup>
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
      <ListGroup label="Attachments">
        <p className="text-sm text-muted">{ATTACHMENT_HELP}</p>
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
