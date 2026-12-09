import { Icon, type IconName } from "../../Icon";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import type { FileShown } from "./file-types";

type FileViewProps = {
  name: string;
  icon: IconName;
  detail: string | null;
  shown: Loadable<FileShown>;
  onRetry: () => void;
};

export function FileView({ name, icon, detail, shown, onRetry }: FileViewProps) {
  return (
    <div className="grid content-start gap-3 px-4 pt-2 pb-6">
      <div className="flex min-h-control-md items-center gap-2">
        <Icon name={icon} className="flex-none text-muted" />
        <h3 className="min-w-0 font-semibold wrap-anywhere">{name}</h3>
        {detail && <span className="flex-none text-xs text-muted">{detail}</span>}
      </div>
      <Loaded state={shown} unavailable="Files are not reported yet" onRetry={onRetry}>
        {(body) => {
          if (body.kind === "note") return <StateLine kind="note" text={body.text} />;
          if (body.kind === "picture") return <img src={body.url} alt={name} width={body.width} height={body.height} className="h-auto max-w-full rounded-control" />;
          if (body.content === "") return <StateLine kind="note" text="Empty file" />;
          return (
            <pre className="m-0 overflow-auto rounded-control bg-sunk p-3 font-mono text-xs leading-relaxed">
              <code>{body.content}</code>
            </pre>
          );
        }}
      </Loaded>
    </div>
  );
}
