import type { HTMLAttributes, ReactNode } from "react";
import { joinClasses } from "./join-classes";
import { ResultRow } from "./result-row";

type TwoPaneProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  list: ReactNode;
  detail: ReactNode;
  isDetailOpen: boolean;
  backTitle: string;
  onBack: () => void;
};

export function TwoPane({ list, detail, isDetailOpen, backTitle, onBack, "data-feature": feature }: TwoPaneProps) {
  return (
    <div className="@container h-full">
      <div className="grid grid-cols-1 @2xl:h-full @2xl:grid-two-pane">
        <div className={joinClasses("@2xl:block @2xl:min-h-0 @2xl:overflow-auto", isDetailOpen && "hidden")}>{list}</div>
        <div data-feature={feature} className={joinClasses("@2xl:block @2xl:min-h-0 @2xl:overflow-auto @2xl:border-l @2xl:border-divider", !isDetailOpen && "hidden")}>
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
