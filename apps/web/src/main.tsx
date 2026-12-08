import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";
import { Home } from "./home";
import { ArtPackProvider } from "./GoblinArt";
import "./styles/app.css";

const Gallery = lazy(() => import("./gallery/gallery").then((module) => ({ default: module.Gallery })));

const root = document.getElementById("root");
if (!root) throw new Error("Goblins Home root is missing");
createRoot(root).render(
  <StrictMode>
    {location.hash === "#gallery" ? (
      <Suspense fallback={null}>
        <Gallery />
      </Suspense>
    ) : (
      <ArtPackProvider>
        <Home />
      </ArtPackProvider>
    )}
  </StrictMode>,
);

if (window.isSecureContext && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/offline-worker.js").catch(() => {
      // The online client also runs in hosts that disallow service workers.
    });
  });
}
