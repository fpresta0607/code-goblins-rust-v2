import type { CanvasHTMLAttributes, Ref } from "react";
import { TextButton } from "../text-button";
import { ActingLine } from "./acting-line";
import { AddressBar } from "./address-bar";
import { LEAVE_KEY, type ActingView, type Control } from "./browser-types";

export type PageEvents = Pick<CanvasHTMLAttributes<HTMLCanvasElement>, "onPointerDown" | "onMouseDown" | "onMouseUp" | "onMouseMove" | "onKeyDown" | "onKeyUp" | "onContextMenu">;

const CONTROL_LABELS: Readonly<Record<Control, string>> = { watching: "Take control", asking: "Taking control", driving: "Release" };

type LivePageProps = {
  acting: ActingView | null;
  control: Control;
  canControl: boolean;
  label: string;
  draft: string;
  refusal: string | null;
  canvasRef: Ref<HTMLCanvasElement>;
  controlRef: Ref<HTMLButtonElement>;
  pageEvents: PageEvents;
  onTake: () => void;
  onRelease: () => void;
  onDraftChange: (draft: string) => void;
  onOpen: () => void;
};

export function LivePage({ acting, control, canControl, label, draft, refusal, canvasRef, controlRef, pageEvents, onTake, onRelease, onDraftChange, onOpen }: LivePageProps) {
  const isDriving = control === "driving";
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {acting && (
        <ActingLine
          acting={acting}
          action={
            canControl && (
              <TextButton ref={controlRef} disabled={control === "asking"} aria-keyshortcuts={isDriving ? LEAVE_KEY : undefined} onClick={isDriving ? onRelease : onTake}>
                {CONTROL_LABELS[control]}
              </TextButton>
            )
          }
        />
      )}
      {!canControl && <p className="flex-none px-4 pb-2 text-xs text-muted">Control needs a wider screen</p>}
      {isDriving && <AddressBar draft={draft} refusal={refusal} onDraftChange={onDraftChange} onOpen={onOpen} />}
      <div data-feature="browser-page" className="relative min-h-browser-page flex-1 bg-sunk">
        <div className="absolute inset-4">
          <canvas
            ref={canvasRef}
            role={isDriving ? "application" : "img"}
            aria-label={label}
            tabIndex={isDriving ? 0 : undefined}
            {...pageEvents}
            className="absolute inset-x-0 top-0 mx-auto max-h-full max-w-full ring-1 ring-divider"
          />
        </div>
      </div>
    </div>
  );
}
