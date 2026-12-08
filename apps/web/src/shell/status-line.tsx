import { joinClasses } from "../ui/join-classes";

type StatusLineProps = {
  text: string;
  tone?: "muted" | "danger";
  className?: string;
};

/** The one line an empty, loading or failed view shows. */
export function StatusLine({ text, tone = "muted", className }: StatusLineProps) {
  return (
    <p role={tone === "danger" ? "alert" : "status"} className={joinClasses("text-sm", tone === "danger" ? "text-danger" : "text-muted", className)}>
      {text}
    </p>
  );
}
