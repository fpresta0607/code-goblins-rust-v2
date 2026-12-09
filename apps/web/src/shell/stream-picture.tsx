import { useMemo, useRef } from "react";
import { createProjectClient } from "../project-api";
import { Picture } from "../ui/stream/picture";
import type { Widget } from "../visual-schema";
import { useShell } from "./shell-context";
import { StreamNote } from "./stream-note";
import { usePicture } from "./use-picture";
import { useSeen } from "./use-seen";

type StreamPictureProps = {
  widget: Extract<Widget, { kind: "image" }>;
  projectId: string;
};

export function StreamPicture({ widget, projectId }: StreamPictureProps) {
  const { token, tiles } = useShell();
  const client = useMemo(() => createProjectClient(token), [token]);
  const frameRef = useRef<HTMLDivElement>(null);
  const isSeen = useSeen(frameRef);
  const picture = usePicture(
    isSeen
      ? async (signal) => {
          const read = await client.picture(projectId, widget.path, signal);
          if (read.sha256 !== widget.sha256) throw new Error("Changed since the goblin showed it");
          return read;
        }
      : null,
    `${projectId}:${widget.path}:${widget.sha256}`,
  );
  if (picture.status === "error" || picture.status === "unavailable") {
    return <StreamNote icon="image" text={widget.title} detail={picture.status === "error" ? picture.message : widget.path} />;
  }
  return (
    <div ref={frameRef} data-feature="stream-picture" data-picture>
      <Picture caption={widget.title} onOpen={() => tiles.open({ kind: "files", projectId, path: widget.path })}>
        {picture.status === "ready" ? (
          <span className="block rounded-surface bg-sunk p-2 ring-1 ring-divider">
            <img src={picture.data.url} alt={widget.title} width={picture.data.width} height={picture.data.height} draggable={false} className="block h-auto max-w-full rounded-control" />
          </span>
        ) : (
          <span aria-hidden="true" className="block aspect-video w-full rounded-control bg-tint" />
        )}
      </Picture>
    </div>
  );
}
