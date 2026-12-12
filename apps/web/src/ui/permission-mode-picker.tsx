import { useEffect, useRef, useState } from "react";
import { Icon, type IconName } from "../Icon";
import type { ApprovalMode } from "../workspace-api";
import { joinClasses } from "./join-classes";
import { PickList } from "./pick-list";
import { MENU_PANEL_CLASSES } from "./slash-menu";
import { TextButton } from "./text-button";

export type ComposerPermission = { mode: ApprovalMode; hasApprovals?: boolean; isBusy?: boolean; onChoose: (mode: ApprovalMode) => void };

const FULL_ACCESS_DETAIL = "Approves all requests except mode changes and requests that can't be shown in full.";

export const PERMISSION_MODES: readonly { id: ApprovalMode; name: string; detail: string; icon: IconName }[] = [
  { id: "supervised", name: "Supervised", detail: "Approves reads in this folder and remembered requests. Asks about everything else.", icon: "shield" },
  { id: "auto_accept_edits", name: "Auto-accept edits", detail: "Also approves file changes in this folder outside .git. Asks before new commands.", icon: "edit" },
  { id: "full_access", name: "Full access", detail: FULL_ACCESS_DETAIL, icon: "warning" },
];

export function PermissionModePicker({ mode, hasApprovals = false, isBusy = false, onChoose }: ComposerPermission) {
  const [panel, setPanel] = useState<"closed" | "list" | "confirm" | "clear">("closed");
  const ownRef = useRef<HTMLDivElement>(null);
  const current = PERMISSION_MODES.find((candidate) => candidate.id === mode) ?? PERMISSION_MODES[0];
  useEffect(() => {
    if (panel === "closed") return;
    const close = (event: PointerEvent) => {
      if (!(event.target instanceof Node && ownRef.current?.contains(event.target))) setPanel("closed");
    };
    document.addEventListener("pointerdown", close);
    return () => document.removeEventListener("pointerdown", close);
  }, [panel]);
  const choose = (next: ApprovalMode) => {
    if (next === mode && hasApprovals) {
      setPanel("clear");
      return;
    }
    if (next === "full_access" && mode !== "full_access") {
      setPanel("confirm");
      return;
    }
    setPanel("closed");
    if (next !== mode) onChoose(next);
  };
  return (
    <div
      ref={ownRef}
      className="contents"
      onKeyDown={(event) => {
        if (event.key === "Escape" && panel !== "closed") {
          event.stopPropagation();
          setPanel("closed");
        }
      }}
    >
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={panel !== "closed"}
        aria-label={`Permission mode: ${current.name}`}
        title={`Permission mode: ${current.name}`}
        disabled={isBusy}
        onClick={() => setPanel(panel === "closed" ? "list" : "closed")}
        className={joinClasses(
          "inline-flex h-control-md flex-none items-center gap-1 rounded-control px-2 font-medium whitespace-nowrap transition-colors hover:bg-tint disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none",
          mode === "full_access" ? "text-waiting" : "text-muted",
        )}
      >
        <Icon name={current.icon} className="flex-none" />
        <span className="hidden @md:inline">{current.name}</span>
      </button>
      {panel !== "closed" && (
        <div className="absolute inset-x-0 bottom-full z-10 mb-2">
          {panel === "list" ? (
            <div className={MENU_PANEL_CLASSES}>
              <PickList
                label="Permission mode"
                items={PERMISSION_MODES.map(({ id, name, detail, icon }) => ({ id, name, detail, icon }))}
                activeId={mode}
                onPick={(id) => choose(id as ApprovalMode)}
              />
            </div>
          ) : (
            <div role="group" aria-label={panel === "clear" ? "Remembered approvals" : "Full access"} className={joinClasses(MENU_PANEL_CLASSES, "grid gap-2 p-3")}>
              {panel === "confirm" && (
                <span className="flex items-center gap-2 font-semibold text-waiting">
                  <Icon name="warning" className="flex-none" />
                  {FULL_ACCESS_DETAIL}
                </span>
              )}
              <div className="flex flex-wrap justify-end gap-1">
                <TextButton onClick={() => setPanel("list")}>Cancel</TextButton>
                <TextButton
                  onClick={() => {
                    setPanel("closed");
                    onChoose(panel === "clear" ? mode : "full_access");
                  }}
                >
                  {panel === "clear" ? "Clear approvals in this chat" : "Turn on"}
                </TextButton>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
