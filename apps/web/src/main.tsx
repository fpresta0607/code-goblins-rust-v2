import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AppRoot } from "./app-root";
import { openOwnerSession } from "./owner-session";
import "./styles/app.css";

const opening = openOwnerSession();
const root = document.getElementById("root");
if (!root) throw new Error("Goblins Home root is missing");
void opening.then((session) =>
  createRoot(root).render(
    <StrictMode>
      <AppRoot session={session} />
    </StrictMode>,
  ),
);

if (window.isSecureContext && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/offline-worker.js").catch(() => {
      // The online client also runs in hosts that disallow service workers.
    });
  });
}
