import { Icon, type IconName } from "../Icon";
import { joinClasses } from "../ui/join-classes";

type StreamNoteProps = {
  icon: IconName;
  text: string;
  /** A second line in the goblin's own words. */
  note?: string;
  /** A second line of raw text, such as an address or what an unknown event carried. */
  detail?: string;
  tone?: "muted" | "danger";
};

/** A plain line in the stream for something that happened and has no row of its own. */
export function StreamNote({ icon, text, note, detail, tone = "muted" }: StreamNoteProps) {
  return (
    <p role={tone === "danger" ? "alert" : undefined} className={joinClasses("flex max-w-measure items-start gap-2 text-sm", tone === "danger" ? "text-danger" : "text-muted")}>
      <Icon name={icon} className="mt-1 flex-none" />
      <span className="min-w-0 wrap-anywhere">
        {text}
        {note && <span className="block text-xs">{note}</span>}
        {detail && <span className="block font-mono text-xs leading-relaxed">{detail}</span>}
      </span>
    </p>
  );
}
