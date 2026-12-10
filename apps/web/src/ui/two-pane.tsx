import type { HTMLAttributes, ReactNode } from "react";
import { joinClasses } from "./join-classes";
import { ResultRow } from "./result-row";

type TwoPaneProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  list: ReactNode;
  detail: ReactNode;
  isDetailOpen: boolean;
  backTitle: string;
  /** The list is a short column of names, so the detail gets more of the width. */
  isNavList?: boolean;
  onBack: () => void;
};

export function TwoPane({ list, detail, isDetailOpen, backTitle, isNavList = false, onBack, "data-feature": feature }: TwoPaneProps) {
  return (
    <div className="@container h-full">
      <div className={joinClasses("grid min-h-full grid-cols-1 @2xl:h-full", isNavList ? "@2xl:grid-nav-pane" : "@2xl:grid-two-pane")}>
        <div className={joinClasses("@2xl:block @2xl:min-h-0 @2xl:overflow-auto", isDetailOpen && "hidden")}>{list}</div>
        <div data-feature={feature} className={joinClasses("flex-col @2xl:flex @2xl:min-h-0 @2xl:overflow-auto @2xl:border-l @2xl:border-divider", isDetailOpen ? "flex" : "hidden")}>
          {isDetailOpen && (
            <div className="px-4 pt-2 @2xl:hidden">
              <ResultRow icon="back" title={backTitle} detail="Back" onClick={onBack} />
            </div>
          )}
          {detail}
        </div>
      </div>
    </div>
  );
}
