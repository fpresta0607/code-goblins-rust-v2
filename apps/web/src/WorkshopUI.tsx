import type { ReactNode } from "react";
import { GoblinPortrait, type GoblinRole } from "./GoblinArt";
import { Icon, type IconName } from "./Icon";

export type QuestState = "ready" | "next" | "locked" | "unknown";

/** A reusable chapter header. Art is decorative; state comes from the controller. */
export function WorkshopBanner({ id, chapter, title, description, role = "ceo", actions }: {
  id: string;
  chapter: string;
  title: string;
  description: string;
  role?: GoblinRole;
  actions?: ReactNode;
}) {
  return <header className="workshop-banner">
    <div className="workshop-banner-portrait"><GoblinPortrait role={role} /></div>
    <div className="workshop-banner-copy">
      <span className="workshop-chapter">{chapter}</span>
      <h2 id={id}>{title}</h2>
      <p>{description}</p>
    </div>
    {actions && <div className="workshop-banner-actions">{actions}</div>}
  </header>;
}

const stateLabel: Record<QuestState, string> = {
  ready: "Ready",
  next: "Next step",
  locked: "Prerequisite needed",
  unknown: "Not checked",
};

/** Real configuration checkpoints, not fictional achievements or completion. */
export function QuestStep({ number, icon, title, description, state, actions }: {
  number: number;
  icon: IconName;
  title: string;
  description: ReactNode;
  state: QuestState;
  actions?: ReactNode;
}) {
  return <li className={"workshop-quest quest-" + state}>
    <div className="workshop-quest-marker" aria-hidden="true">
      <span>{String(number).padStart(2, "0")}</span>
      <Icon name={state === "ready" ? "check" : icon} />
    </div>
    <div className="workshop-quest-body">
      <span className="workshop-quest-state">{stateLabel[state]}</span>
      <strong>{title}</strong>
      <p>{description}</p>
    </div>
    {actions && <div className="workshop-quest-actions">{actions}</div>}
  </li>;
}

/** A navigation choice opens an existing tool; it never starts an operation. */
export function WorkshopRoute({ icon, title, description, role, disabled, onClick }: {
  icon: IconName;
  title: string;
  description: string;
  role: GoblinRole;
  disabled?: boolean;
  onClick: () => void;
}) {
  return <button type="button" className="workshop-route" disabled={disabled} onClick={onClick}>
    <GoblinPortrait role={role} />
    <span className="workshop-route-copy">
      <strong><Icon name={icon} />{title}</strong>
      <small>{description}</small>
    </span>
  </button>;
}
