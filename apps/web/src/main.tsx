import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { AppRoot } from "./app-root";
import { openOwnerSession, ownerToken } from "./owner-session";
import { engineKeeper } from "./shell/kept-preferences";
import { keepPreferencesInEngine, unsavedPreferences } from "./shell/preferences";
import "./styles/app.css";

const opening = openOwnerSession().then(async (session) => {
  if (session.isOpen) await keepPreferencesInEngine(engineKeeper(ownerToken()));
  return session;
});
window.addEventListener("goblins-save", (event) => {
  if (!(event instanceof CustomEvent) || typeof event.detail !== "function") return;
  const acknowledge = event.detail;
  document.documentElement.inert = true;
  void opening.then(unsavedPreferences.flush).then(acknowledge, () => acknowledge(false));
});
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
