import { useRef, type ReactNode } from "react";
import type { ShowPicture } from "../shows-api";
import { useShell } from "./shell-context";
import { usePicture } from "./use-picture";
import { useSeen } from "./use-seen";

type SquarePictureProps = {
  picture: ShowPicture;
  alt: string;
  fallback: ReactNode;
};

export function SquarePicture({ picture, alt, fallback }: SquarePictureProps) {
  const { showsClient } = useShell();
  const frameRef = useRef<HTMLSpanElement>(null);
  const isSeen = useSeen(frameRef);
  const shown = usePicture(isSeen ? (signal) => showsClient.picture(picture.sha256, signal) : null, picture.sha256);
  return (
    <span ref={frameRef} className="grid size-full place-items-center p-1">
      {shown.status === "ready" ? <img src={shown.data.url} alt={alt} draggable={false} className="size-full rounded-control object-cover object-top" /> : fallback}
    </span>
  );
}
