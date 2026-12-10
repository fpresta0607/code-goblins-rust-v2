import type { CanvasHTMLAttributes, ReactNode, Ref } from "react";
import { emptyPanel } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { ActingLine } from "./acting-line";
import type { ActingView } from "./browser-types";

export type PageEvents = Pick<CanvasHTMLAttributes<HTMLCanvasElement>, "onPointerDown" | "onMouseDown" | "onMouseUp" | "onMouseMove" | "onKeyDown" | "onKeyUp" | "onContextMenu">;

type LivePageProps = {
  addressLine: ReactNode;
  tabList: ReactNode;
  acting: ActingView | null;
  actions: ReactNode;
  hasTab: boolean;
  /** Absent where no further tab can be opened. */
  onNewTab?: () => void;
  isNarrow: boolean;
  isInteractive: boolean;
  label: string;
  canvasRef: Ref<HTMLCanvasElement>;
  pageEvents: PageEvents;
};

export function LivePage({ addressLine, tabList, acting, actions, hasTab, onNewTab, isNarrow, isInteractive, label, canvasRef, pageEvents }: LivePageProps) {
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {addressLine}
      {tabList}
      <div className={tabList ? "hidden" : "flex min-h-0 flex-1 flex-col"}>
        {acting && <ActingLine acting={acting} action={actions} />}
        {isNarrow && <p className="flex-none px-4 pb-2 text-xs text-muted">Control needs a wider screen</p>}
        {!hasTab && <EmptyState {...emptyPanel("pages", { "new-tab": onNewTab })} />}
        <div data-feature="browser-page" className={hasTab ? "relative min-h-browser-page flex-1 bg-sunk" : "hidden"}>
          <div className="absolute inset-4">
            <canvas
              ref={canvasRef}
              role={isInteractive ? "application" : "img"}
              aria-label={label}
              tabIndex={isInteractive ? 0 : undefined}
              {...pageEvents}
              className="absolute inset-x-0 top-0 mx-auto max-h-full max-w-full ring-1 ring-divider"
            />
          </div>
        </div>
      </div>
    </div>
  );
}
