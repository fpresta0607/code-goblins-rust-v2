import { toWords, type PermissionState, type StreamBlock } from "../stream-items";
import { Keycap } from "../ui/keycap";
import { PlanCard } from "../ui/stream/plan-card";
import { UserMessage } from "../ui/stream/user-message";
import { WorkingLine } from "../ui/stream/working-line";
import { Artifact } from "./artifact";
import { MarkdownText } from "./markdown-text";
import { useShell } from "./shell-context";
import { StreamNote } from "./stream-note";
import { ToolFold } from "./tool-fold";
import { ToolRow } from "./tool-row";

const SETTLED_PERMISSION_WORDS: Readonly<Record<Exclude<PermissionState, "waiting">, string>> = {
  answered: "Permission answered",
  cancelled: "Permission cancelled",
  expired: "Permission expired",
};

type StreamBlockViewProps = {
  block: StreamBlock;
  pointsToCards: boolean;
  onPickChoice?: (option: string) => void;
};

/** One block of the stream, for the CEO and every goblin alike. */
export function StreamBlockView({ block, pointsToCards, onPickChoice }: StreamBlockViewProps) {
  const { decisions, openCommandCenter } = useShell();
  switch (block.kind) {
    case "user":
      return <UserMessage>{block.text}</UserMessage>;
    case "text":
      return <MarkdownText text={block.text} />;
    case "artifact":
      return <Artifact widget={block.widget} onPickChoice={onPickChoice} />;
    case "tools":
      return (
        <div className="grid gap-1">
          {block.tools.map((tool) => (
            <ToolRow key={tool.id} tool={tool} />
          ))}
        </div>
      );
    case "fold":
      return <ToolFold tools={block.tools} />;
    case "plan":
      return (
        <>
          <PlanCard title="Plan" steps={block.steps} />
          {block.hasMoreSteps && <StreamNote icon="list" text="More steps not shown" />}
        </>
      );
    case "permission":
      if (block.state !== "waiting") return <StreamNote icon="shield" text={`${SETTLED_PERMISSION_WORDS[block.state]}: ${block.title}`} />;
      // The chat points to the card and never repeats it.
      if (!pointsToCards) return null;
      return (
        <div>
          <Keycap icon="inbox" count={decisions.queue.length || undefined} onClick={openCommandCenter}>
            Command Center
          </Keycap>
        </div>
      );
    case "note":
      return <StreamNote icon={block.tone === "danger" ? "warning" : "issue"} tone={block.tone} text={block.text} />;
    case "unknown":
      return <StreamNote icon="question" text={block.count > 1 ? `${toWords(block.eventKind)}, ${block.count} events` : toWords(block.eventKind)} detail={block.text || undefined} />;
    case "working":
      return <WorkingLine phase={block.phase} />;
  }
}
