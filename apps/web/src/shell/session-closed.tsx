import { useEffect } from "react";
import { applyTheme, readTheme } from "../theme";
import { Keycap } from "../ui/keycap";
import { PixelHeading } from "../ui/pixel-heading";

export const LAUNCH_AGAIN_PATH = "/launch-again";

export function SessionClosed({ isShell }: { isShell: boolean }) {
  useEffect(() => applyTheme(readTheme(localStorage), document.documentElement), []);
  return (
    <main className="ui grid h-dvh place-items-center bg-canvas font-body text-sm text-text">
      <div className="grid justify-items-center gap-4 text-center">
        <PixelHeading as="h1">Open Goblins again</PixelHeading>
        {isShell ? (
          <Keycap onClick={() => window.location.assign(LAUNCH_AGAIN_PATH)}>Try again</Keycap>
        ) : (
          <p className="text-muted">
            Run <code className="font-mono text-text">goblinsd open</code>
          </p>
        )}
      </div>
    </main>
  );
}
