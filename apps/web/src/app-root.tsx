import { Suspense, lazy, useSyncExternalStore } from "react";
import { ArtPackProvider } from "./GoblinArt";
import type { OwnerSession } from "./owner-session";
import { ShellApp } from "./shell/app";
import { SessionClosed } from "./shell/session-closed";

const Gallery = lazy(() => import("./gallery/gallery").then((module) => ({ default: module.Gallery })));
// The classic workspace keeps the panes the shell has not taken over yet.
const LegacyHome = lazy(() => import("./home").then((module) => ({ default: module.Home })));

function subscribeToHash(notify: () => void) {
  window.addEventListener("hashchange", notify);
  return () => window.removeEventListener("hashchange", notify);
}

/** The shell is the application. #legacy and #gallery are the two other pages. */
export function AppRoot({ session }: { session: OwnerSession }) {
  const hash = useSyncExternalStore(subscribeToHash, () => window.location.hash);
  if (hash === "#gallery") {
    return (
      <Suspense fallback={null}>
        <Gallery />
      </Suspense>
    );
  }
  if (!session.isOpen) return <SessionClosed isShell={session.isShell} />;
  if (hash === "#legacy") {
    return (
      <Suspense fallback={null}>
        <ArtPackProvider>
          <LegacyHome />
        </ArtPackProvider>
      </Suspense>
    );
  }
  return <ShellApp />;
}
