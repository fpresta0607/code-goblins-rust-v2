import { useEffect } from "react";
import type { Point } from "../plan-notes";
import { MarkedPicture, type PictureMark } from "../ui/cards/marked-picture";
import { Loaded } from "../ui/loaded";
import { useLoadable } from "../ui/use-loadable";
import type { Widget } from "../visual-schema";
import { useShell } from "./shell-context";

type PlanPictureProps = {
  projectId: string;
  picture: Extract<Widget, { kind: "image" }>;
  point: Point | null;
  marks: readonly PictureMark[];
  onPlace?: (point: Point) => void;
  onTakeNote?: () => void;
  onGoToNote?: (number: number) => void;
};

export function PlanPicture({ projectId, picture, point, marks, onPlace, onTakeNote, onGoToNote }: PlanPictureProps) {
  const { api } = useShell();
  const { state, reload } = useLoadable(async (signal) => {
    const loaded = await api.image(projectId, picture.path, signal);
    if (loaded.sha256 !== picture.sha256) throw new Error("This picture changed after the plan was sent");
    return { url: URL.createObjectURL(loaded.blob), width: loaded.width, height: loaded.height };
  }, `${projectId}:${picture.path}:${picture.sha256}`);
  const url = state.status === "ready" ? state.data.url : null;
  useEffect(
    () => () => {
      if (url) URL.revokeObjectURL(url);
    },
    [url],
  );
  return (
    <div data-feature="plan-picture">
      <Loaded state={state} unavailable="Pictures are not reported yet" onRetry={reload}>
        {(shown) => (
          <MarkedPicture title={picture.title} point={point} marks={marks} onPlace={onPlace} onTakeNote={onTakeNote} onGoToNote={onGoToNote}>
            <img src={shown.url} alt={picture.title} width={shown.width} height={shown.height} draggable={false} className="block h-auto w-full rounded-control" />
          </MarkedPicture>
        )}
      </Loaded>
    </div>
  );
}
