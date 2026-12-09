import type { ButtonHTMLAttributes, ReactNode } from "react";
import { Icon, type IconName } from "../Icon";
import { Goblin } from "./goblin";
import { joinClasses } from "./join-classes";

type RowLead = { icon: IconName; persona?: never } | { persona: string; icon?: never };

type ResultRowProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type" | "className" | "children" | "title"> &
  RowLead & {
    title: string;
    detail: ReactNode;
    isActive?: boolean;
  };

export function ResultRow({ icon, persona, title, detail, isActive = false, ...buttonProps }: ResultRowProps) {
  return (
    <button
      type="button"
      {...buttonProps}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isActive && "bg-tint",
      )}
    >
      {persona === undefined ? <Icon name={icon} className="mx-1 flex-none text-muted" /> : <Goblin persona={persona} state="idle" size="sm" />}
      <span className="min-w-0">
        <span className="block leading-snug font-semibold wrap-anywhere">{title}</span>
        <span className="flex items-center gap-1 text-xs text-muted wrap-anywhere">{detail}</span>
      </span>
    </button>
  );
}
