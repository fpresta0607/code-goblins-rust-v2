import { toWords, type PermissionState, type StreamBlock } from "../stream-items";
import { Keycap } from "../ui/keycap";
import { HelperRow } from "../ui/stream/helper-row";
import { PlanCard } from "../ui/stream/plan-card";
import { UserMessage } from "../ui/stream/user-message";
import { WorkingLine } from "../ui/stream/working-line";
import { Artifact } from "./artifact";
import { CompactionRow } from "./compaction-row";
import { MarkdownText } from "./markdown-text";
import { useShell } from "./shell-context";
import { StreamFile } from "./stream-file";
import { StreamNote } from "./stream-note";
import { ThoughtFold } from "./thought-fold";
import { ToolFold } from "./tool-fold";
import { ToolRow } from "./tool-row";

const SETTLED_PERMISSION_WORDS: Readonly<Record<Exclude<PermissionState, "waiting">, string>> = {
  answered: "Permission answered",
  cancelled: "Permission cancelled",
  expired: "Permission expired",
};

type StreamBlockViewProps = {
  block: StreamBlock;
  chatId: string;
  turnId: string;
  pointsToCards: boolean;
  onPickChoice?: (option: string) => void;
  projectId: string | null;
};

/** One block of the stream, for the CEO and every goblin alike. */
export function StreamBlockView({ block, chatId, turnId, pointsToCards, projectId, onPickChoice }: StreamBlockViewProps) {
  const { waitingCount, openCommandCenter, tiles } = useShell();
  switch (block.kind) {
    case "report":
      return <div className="whitespace-pre-wrap wrap-anywhere">{block.text}</div>;
    case "user":
      return <UserMessage>{block.text}</UserMessage>;
    case "text":
      return <MarkdownText text={block.text} />;
    case "thought":
      return <ThoughtFold thought={block} />;
    case "attachment":
      return <StreamNote icon={block.attachment.icon} text={block.attachment.label} detail={block.attachment.detail || undefined} />;
    case "file":
      return <StreamFile name={block.name} path={block.path} projectId={projectId} />;
    case "artifact":
      return <Artifact part={block.part} projectId={projectId} onPickChoice={onPickChoice} onOpen={() => tiles.open({ kind: "artifact", chatId, turnId, blockId: block.id })} />;
    case "tools":
      return (
        <div className="grid grid-cols-1 gap-1">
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
    case "plan-text":
      return (
        <div className="grid grid-cols-1 gap-1">
          <span className="flex flex-wrap items-baseline gap-x-3">
            <span className="leading-snug font-semibold">Plan</span>
            {block.path && <span className="min-w-0 font-mono text-xs leading-relaxed wrap-anywhere text-muted">{block.path}</span>}
          </span>
          <MarkdownText text={block.text} />
        </div>
      );
    case "helper":
      return <HelperRow persona="general" state={block.state} name={block.name} task={block.task} />;
    case "permission":
      if (block.state !== "waiting") return <StreamNote icon="shield" text={`${SETTLED_PERMISSION_WORDS[block.state]}: ${block.title}`} />;
      // The chat points to the card and never repeats it.
      if (!pointsToCards) return null;
      return (
        <div>
          <Keycap icon="inbox" count={waitingCount || undefined} onClick={openCommandCenter}>
            Command Center
          </Keycap>
        </div>
      );
    case "notice":
      return (
        <StreamNote
          icon={block.severity === "info" ? "alert" : "warning"}
          tone={block.severity === "error" ? "danger" : "muted"}
          text={block.title || block.description || "Notice"}
          note={block.title && block.description ? block.description : undefined}
        />
      );
    case "compaction":
      return <CompactionRow compaction={block} />;
    case "note":
      return <StreamNote icon={block.tone === "danger" ? "warning" : "issue"} tone={block.tone} text={block.text} />;
    case "unknown":
      return <StreamNote icon="question" text={block.count > 1 ? `${toWords(block.eventKind)}, ${block.count} events` : toWords(block.eventKind)} detail={block.text || undefined} />;
    case "working":
      return <WorkingLine phase={block.phase} activity={block.activity} />;
  }
}
