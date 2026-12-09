const APP_TITLE = "Goblins";

export function windowTitle(waitingCount: number): string {
  return waitingCount > 0 ? `(${waitingCount}) ${APP_TITLE}` : APP_TITLE;
}
