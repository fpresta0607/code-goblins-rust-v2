import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Home } from "./home";
import { ArtPackProvider } from "./GoblinArt";
import "flexlayout-react/style/alpha_dark.css";
import "./styles.css";
import "./arcade-keycaps.css";
import "./design-system/workshop.css";
import "./design-system/workspace-skin.css";

const root = document.getElementById("root");
if (!root) throw new Error("Goblins Home root is missing");
createRoot(root).render(
  <StrictMode>
    <ArtPackProvider><Home /></ArtPackProvider>
  </StrictMode>,
);

if (window.isSecureContext && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/offline-worker.js").catch(() => {
      // The online client also runs in hosts that disallow service workers.
    });
  });
}
