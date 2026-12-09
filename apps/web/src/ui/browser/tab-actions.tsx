import type { Ref } from "react";
import { IconButton } from "../icon-button";
import { TextButton } from "../text-button";
import { LEAVE_KEY, type Control } from "./browser-types";

const CONTROL_LABELS: Readonly<Record<Control, string>> = { watching: "Take control", asking: "Taking control", driving: "Release" };

type TabActionsProps = {
  control: Control;
  canControl: boolean;
  canOpenInMyTab: boolean;
  controlRef?: Ref<HTMLButtonElement>;
  onTake: () => void;
  onRelease: () => void;
  onOpenInMyTab: () => void;
};

export function TabActions({ control, canControl, canOpenInMyTab, controlRef, onTake, onRelease, onOpenInMyTab }: TabActionsProps) {
  const isDriving = control === "driving";
  const actions = (
    <>
      <IconButton icon="external" label="Open in my tab" disabled={!canOpenInMyTab} onClick={onOpenInMyTab} />
      {canControl && (
        <TextButton ref={controlRef} disabled={control === "asking"} aria-keyshortcuts={isDriving ? LEAVE_KEY : undefined} onClick={isDriving ? onRelease : onTake}>
          {CONTROL_LABELS[control]}
        </TextButton>
      )}
    </>
  );
  return isDriving ? (
    <div data-feature="browser-control" className="flex flex-none items-center gap-2">
      {actions}
    </div>
  ) : (
    <div className="flex flex-none items-center gap-2">{actions}</div>
  );
}
