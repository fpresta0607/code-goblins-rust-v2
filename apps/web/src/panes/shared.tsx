import type { ReactNode } from "react";
import { Icon, type IconName } from "../Icon";
import type { Project } from "../workspace-api";
import type { ViewConfig } from "../workspace-layout";

export interface PaneProps {
  view: ViewConfig;
  project: Project;
  bind: (reference: string, name?: string) => void;
}
export const label = (value: string) =>
  value.replaceAll("_", " ").replace(/^./, (c) => c.toUpperCase());
export function Status({ value }: { value: string }) {
  return <span className={`status status-${value}`}>{label(value)}</span>;
}
export function Empty({
  icon,
  title,
  children,
}: {
  icon: IconName;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className="pane-empty">
      <Icon name={icon} />
      <h3>{title}</h3>
      {children}
    </div>
  );
}
export function ErrorText({ children }: { children?: ReactNode }) {
  return children ? (
    <p className="inline-error" role="alert">
      {children}
    </p>
  ) : null;
}
export function Toolbar({ children }: { children: ReactNode }) {
  return <div className="pane-toolbar">{children}</div>;
}
export function IconButton({
  icon,
  title,
  onClick,
  disabled,
}: {
  icon: IconName;
  title: string;
  onClick: () => void;
  disabled?: boolean;
}) {
  return (
    <button
      className="icon-button"
      title={title}
      aria-label={title}
      onClick={onClick}
      disabled={disabled}
    >
      <Icon name={icon} />
    </button>
  );
}
export function JsonResult({ value }: { value: unknown }) {
  return <pre className="code-view">{JSON.stringify(value, null, 2)}</pre>;
}
export const shortPath = (path: string) =>
  path.split("/").filter(Boolean).slice(-2).join("/");
