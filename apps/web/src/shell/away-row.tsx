import type { HTMLAttributes } from "react";
import type { ComposerMode } from "../ui/composer-mode";
import { NavRow } from "../ui/nav-row";
import { useShell } from "./shell-context";

type AwayRowLook = { icon: "moon" | "warning"; label: string; tone: "muted" | "waiting" | "danger"; isPressed?: boolean };

const LOOKS: Readonly<Record<ComposerMode, AwayRowLook>> = {
  checking: { icon: "moon", label: "Away", tone: "muted" },
  ask: { icon: "moon", label: "Away", tone: "muted", isPressed: false },
  away: { icon: "moon", label: "Away", tone: "waiting", isPressed: true },
  saving: { icon: "moon", label: "Saving report", tone: "muted" },
  unreadable: { icon: "warning", label: "Reset Away", tone: "danger" },
  unknown: { icon: "moon", label: "Away", tone: "muted" },
};

export function AwayRow({ isCollapsed, "data-feature": feature }: Pick<HTMLAttributes<HTMLButtonElement>, "data-feature"> & { isCollapsed: boolean }) {
  const { away } = useShell();
  const look = LOOKS[away.mode];
  return (
    <NavRow
      icon={look.icon}
      label={look.label}
      tone={look.tone}
      isCollapsed={isCollapsed}
      aria-pressed={look.isPressed}
      disabled={!away.switchMode}
      data-feature={feature}
      onClick={away.switchMode}
    />
  );
}
