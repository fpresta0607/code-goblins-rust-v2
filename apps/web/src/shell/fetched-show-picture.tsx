import { useRef } from "react";
import type { ShowPicture as ShowPictureRecord } from "../shows-api";
import { ShowPicture } from "../ui/stream/show-picture";
import { useShell } from "./shell-context";
import { StreamNote } from "./stream-note";
import { usePicture } from "./use-picture";
import { useSeen } from "./use-seen";

type FetchedShowPictureProps = {
  picture: ShowPictureRecord;
  alt: string;
  label?: string;
  onOpen?: () => void;
};

export function FetchedShowPicture({ picture, alt, label, onOpen }: FetchedShowPictureProps) {
  const { showsClient } = useShell();
  const frameRef = useRef<HTMLDivElement>(null);
  const isSeen = useSeen(frameRef);
  const shown = usePicture(isSeen ? (signal) => showsClient.picture(picture.sha256, signal) : null, picture.sha256);
  if (shown.status === "error" || shown.status === "unavailable") {
    return <StreamNote icon="image" text={label ?? "Picture"} note={shown.status === "error" ? shown.message : "Not served"} />;
  }
  return (
    <div ref={frameRef} className="min-w-0">
      <ShowPicture
        url={shown.status === "ready" ? shown.data.url : null}
        alt={alt}
        width={picture.width}
        height={picture.height}
        label={label}
        isLoading={isSeen && shown.status === "loading"}
        shouldFadeIn
        onOpen={onOpen}
      />
    </div>
  );
}
