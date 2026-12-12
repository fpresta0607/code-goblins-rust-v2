import { useMemo, useRef } from "react";
import { createProjectClient } from "../project-api";
import { ShowPicture } from "../ui/stream/show-picture";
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
          if (read.blob.type !== "image/png" && read.blob.type !== "image/jpeg") throw new Error("Expected PNG or JPEG");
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
    <div ref={frameRef} data-feature="stream-picture" className="min-w-0">
      {picture.status === "ready" ? (
        <ShowPicture
          url={picture.data.url}
          alt={widget.title}
          width={picture.data.width}
          height={picture.data.height}
          label={widget.title}
          onOpen={() => tiles.open({ kind: "files", projectId, path: widget.path })}
        />
      ) : (
        <span aria-hidden="true" className="block aspect-video w-shot max-w-full rounded-surface bg-tint" />
      )}
    </div>
  );
}
