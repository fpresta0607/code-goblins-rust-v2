import { useEffect } from "react";
import type { Picture } from "../project-api";
import type { Loadable } from "../ui/loadable";
import { useLoadable } from "../ui/use-loadable";

export type ShownPicture = { url: string; width: number; height: number };

export function usePicture(load: ((signal: AbortSignal) => Promise<Picture>) | null, key: string): Loadable<ShownPicture> {
  const { state } = useLoadable(
    load === null
      ? null
      : async (signal) => {
          const picture = await load(signal);
          const url = URL.createObjectURL(picture.blob);
          const decoded = new Image();
          decoded.src = url;
          try {
            await decoded.decode();
          } catch (error) {
            URL.revokeObjectURL(url);
            throw error;
          }
          return { url, width: picture.width, height: picture.height };
        },
    key,
  );
  const url = state.status === "ready" ? state.data.url : null;
  useEffect(
    () => () => {
      if (url) URL.revokeObjectURL(url);
    },
    [url],
  );
  return state;
}
