import { useEffect, useRef } from "react";
import { pageLabel } from "../shell/browser-model";
import { BrowserLine } from "../ui/browser/browser-line";
import type { ActingView, BrowserLineView, Control } from "../ui/browser/browser-types";
import { LivePage } from "../ui/browser/live-page";
import { SAMPLE_ADDRESS } from "./browser-fixtures";
import { noop } from "./fixtures";
import samplePage from "./sample-page.jpg";
import { StateTile } from "./state-tile";

type ShownPage = { acting: ActingView; control: Control; canControl: boolean; draft: string; refusal: string | null };

type BrowserStateProps = { detail: string } & ({ line: BrowserLineView; page?: never } | { page: ShownPage; line?: never });

export function BrowserState({ detail, line, page }: BrowserStateProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const controlRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let isGone = false;
    void fetch(samplePage)
      .then((response) => response.blob())
      .then((blob) => createImageBitmap(blob))
      .then((bitmap) => {
        if (!isGone) {
          canvas.width = bitmap.width;
          canvas.height = bitmap.height;
          canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
        }
        bitmap.close();
      });
    return () => {
      isGone = true;
    };
  }, []);

  return (
    <StateTile isBare icon="globe" name="Browser" detail={detail}>
      {line && <BrowserLine line={line} onReconnect={noop} />}
      {page && (
        <LivePage
          {...page}
          label={pageLabel(SAMPLE_ADDRESS, page.acting)}
          canvasRef={canvasRef}
          controlRef={controlRef}
          pageEvents={{}}
          onTake={noop}
          onRelease={noop}
          onDraftChange={noop}
          onOpen={noop}
        />
      )}
    </StateTile>
  );
}
