import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Home } from "./home";
import "flexlayout-react/style/alpha_dark.css";
import "./styles.css";
import "./arcade-keycaps.css";

const root = document.getElementById("root");
if (!root) throw new Error("Goblins Home root is missing");
createRoot(root).render(
  <StrictMode>
    <Home />
  </StrictMode>,
);

if (window.isSecureContext && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/offline-worker.js").catch(() => {
      // The online client also runs in hosts that disallow service workers.
    });
  });
}
