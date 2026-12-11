import { useEffect, useRef, useState } from "react";
import { Icon, type IconName } from "../Icon";
import type { ApprovalMode } from "../workspace-api";
import { joinClasses } from "./join-classes";
import { PickList } from "./pick-list";
import { MENU_PANEL_CLASSES } from "./slash-menu";
import { TextButton } from "./text-button";

export type ComposerPermission = { mode: ApprovalMode; isBusy?: boolean; onChoose: (mode: ApprovalMode) => void };

export const PERMISSION_MODES: readonly { id: ApprovalMode; name: string; detail: string; icon: IconName }[] = [
  { id: "supervised", name: "Supervised", detail: "Asks before commands and file changes", icon: "shield" },
  { id: "auto_accept_edits", name: "Auto-accept edits", detail: "Asks before commands only", icon: "edit" },
  { id: "full_access", name: "Full access", detail: "Never asks", icon: "warning" },
];

/** The conversation's one permission mode, named as T3 Code names it, and only its icon where the composer is narrow.
 * Full access is confirmed before it is chosen. */
export function PermissionModePicker({ mode, isBusy = false, onChoose }: ComposerPermission) {
  const [panel, setPanel] = useState<"closed" | "list" | "confirm">("closed");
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
            <div role="group" aria-label="Full access" className={joinClasses(MENU_PANEL_CLASSES, "grid gap-2 p-3")}>
              <span className="flex items-center gap-2 font-semibold text-waiting">
                <Icon name="warning" className="flex-none" />
                Never asks before it acts
              </span>
              <div className="flex justify-end gap-1">
                <TextButton onClick={() => setPanel("list")}>Cancel</TextButton>
                <TextButton
                  onClick={() => {
                    setPanel("closed");
                    onChoose("full_access");
                  }}
                >
                  Turn on
                </TextButton>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
