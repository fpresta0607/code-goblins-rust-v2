import { NavRow } from "../ui/nav-row";
import { Wordmark } from "../ui/wordmark";
import { noop } from "./fixtures";

export function FirstLaunchSidebar() {
  return (
    <aside aria-label="Crew" className="hidden min-w-0 flex-col gap-1 border-r border-divider bg-sunk p-3 lg:flex">
      <Wordmark />
      <div className="mt-auto">
        <NavRow icon="settings" label="Settings" onClick={noop} />
      </div>
    </aside>
  );
}
