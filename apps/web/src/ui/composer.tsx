import type { ReactNode } from "react";
import { Icon } from "../Icon";
import { HarnessMark } from "./harness-mark";
import { IconButton } from "./icon-button";
import { joinClasses } from "./join-classes";
import { Keycap } from "./keycap";
import { Pick } from "./pick";

type PickControl = { value: string; onPick: () => void };

type ComposerProps = {
  variant: "hero" | "dock";
  draft: string;
  placeholder: string;
  harness: string;
  model: PickControl & { effort: string };
  project?: PickControl;
  permissions?: PickControl;
  onDraftChange: (draft: string) => void;
  onAttach: () => void;
  onDictate: () => void;
  onSend: () => void;
};

export function Composer({
  variant,
  draft,
  placeholder,
  harness,
  model,
  project,
  permissions,
  onDraftChange,
  onAttach,
  onDictate,
  onSend,
}: ComposerProps) {
  const isHero = variant === "hero";
  const field = (
    <textarea
      aria-label={placeholder}
      value={draft}
      placeholder={placeholder}
      rows={1}
      onChange={(event) => onDraftChange(event.target.value)}
      className={joinClasses(
        "block w-full resize-none bg-transparent p-1 text-text placeholder:text-muted",
        isHero ? "min-h-composer-input text-lg" : "flex-1 text-md",
      )}
    />
  );
  const modelPick: ReactNode = isHero ? (
    <Pick
      isLarge
      lead={<HarnessMark harness={harness} className="size-icon-lg" />}
      label="Model"
      value={model.value}
      note={model.effort}
      onClick={model.onPick}
    />
  ) : (
    <IconButton isStrong mark={<HarnessMark harness={harness} />} label="Model" onClick={model.onPick} />
  );

  if (!isHero) {
    return (
      <div className="flex items-center gap-1 rounded-surface border-2 border-edge bg-surface p-2">
        <IconButton isStrong icon="attach" label="Attach" onClick={onAttach} />
        {field}
        {modelPick}
        <IconButton isStrong icon="mic" label="Dictate" onClick={onDictate} />
        <IconButton isSend icon="send" label="Send" onClick={onSend} />
      </div>
    );
  }

  return (
    <div className="composer-hero grid w-composer max-w-full gap-2 rounded-surface border-2 px-4 pt-4 pb-3">
      {field}
      <div className="flex items-center gap-2">
        <IconButton isLarge isStrong icon="attach" label="Attach" onClick={onAttach} />
        {project && (
          <Pick
            isLarge
            lead={<Icon name="folder" className="size-icon-lg" />}
            label="Project"
            value={project.value}
            onClick={project.onPick}
          />
        )}
        {modelPick}
        {permissions && (
          <Pick
            isLarge
            lead={<Icon name="shield" className="size-icon-lg" />}
            label="Permissions"
            value={permissions.value}
            onClick={permissions.onPick}
          />
        )}
        <span className="flex-1" />
        <IconButton isLarge isStrong icon="mic" label="Dictate" onClick={onDictate} />
        <Keycap isLarge icon="send" onClick={onSend}>
          Send
        </Keycap>
      </div>
    </div>
  );
}
