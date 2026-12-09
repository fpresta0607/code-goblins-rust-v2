import type { HTMLAttributes, ReactNode, Ref } from "react";
import { joinClasses } from "./join-classes";

type DialogueFrameProps = Pick<HTMLAttributes<HTMLDivElement>, "role" | "aria-label" | "data-feature" | "onKeyDown"> & {
  children: ReactNode;
  className?: string;
  bodyClassName?: string;
  ref?: Ref<HTMLDivElement>;
};

export function DialogueFrame({ children, className, bodyClassName = "grid grid-cols-1 gap-3 p-4", ...frameProps }: DialogueFrameProps) {
  return (
    <div data-frame="" {...frameProps} className={joinClasses("dialogue-frame", className)}>
      <div className={joinClasses("dialogue-inner", bodyClassName)}>{children}</div>
    </div>
  );
}
