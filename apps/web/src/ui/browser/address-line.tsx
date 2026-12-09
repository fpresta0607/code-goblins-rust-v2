import type { Ref } from "react";
import type { GoTarget } from "../../browser-api";
import { Icon } from "../../Icon";
import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import type { TabOwnerView } from "./browser-types";

type AddressLineProps = {
  tabCount: number;
  isTabListOpen: boolean;
  owner: TabOwnerView | null;
  value: string;
  isEditable: boolean;
  canBack: boolean;
  canForward: boolean;
  canReload: boolean;
  isFolded: boolean;
  isMenuOpen: boolean;
  mark: string | null;
  refusal: string | null;
  fieldRef?: Ref<HTMLInputElement>;
  tabButtonRef?: Ref<HTMLButtonElement>;
  onTabs: () => void;
  onMenu: () => void;
  onGo: (to: GoTarget) => void;
  onChange: (value: string) => void;
  onOpen: () => void;
  onRevert: () => void;
};

export function AddressLine({
  tabCount,
  isTabListOpen,
  owner,
  value,
  isEditable,
  canBack,
  canForward,
  canReload,
  isFolded,
  isMenuOpen,
  mark,
  refusal,
  fieldRef,
  tabButtonRef,
  onTabs,
  onMenu,
  onGo,
  onChange,
  onOpen,
  onRevert,
}: AddressLineProps) {
  return (
    <div data-feature="browser-address" className="grid flex-none gap-1 px-4 py-2">
      <div className="flex flex-wrap items-center gap-x-1 gap-y-2">
        <IconButton
          ref={tabButtonRef}
          label={tabCount === 1 ? "1 tab" : `${tabCount} tabs`}
          aria-expanded={isTabListOpen}
          isStrong
          mark={<span className="grid size-icon-lg place-items-center rounded-control text-xs font-semibold ring-1 ring-current">{tabCount}</span>}
          onClick={onTabs}
        />
        {isFolded ? (
          <IconButton icon="more" label="Back and forward" aria-expanded={isMenuOpen} disabled={!canBack && !canForward} onClick={onMenu} />
        ) : (
          <>
            <IconButton icon="back" label="Back" disabled={!canBack} onClick={() => onGo("back")} />
            <IconButton icon="next" label="Forward" disabled={!canForward} onClick={() => onGo("forward")} />
          </>
        )}
        <IconButton icon="refresh" label="Reload" disabled={!canReload} onClick={() => onGo("reload")} />
        <div className="field-frame flex h-control-lg min-w-0 flex-1 basis-address items-center gap-2 rounded-control bg-sunk px-3 text-muted">
          {owner?.kind === "goblin" ? (
            <>
              <Goblin persona={owner.persona} state={owner.state} size="sm" />
              <span className="flex-none font-semibold text-text">{owner.name}</span>
            </>
          ) : (
            <Icon name="globe" className="flex-none" />
          )}
          <input
            ref={fieldRef}
            aria-label="Address"
            value={value}
            readOnly={!isEditable}
            enterKeyHint="go"
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => onChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && isEditable) {
                event.preventDefault();
                onOpen();
              }
              if (event.key === "Escape" && isEditable) {
                event.preventDefault();
                onRevert();
              }
            }}
            className="min-w-0 flex-1 text-text"
          />
        </div>
      </div>
      {isFolded && isMenuOpen && (
        <div role="group" aria-label="Back and forward" className="flex items-center gap-2">
          <TextButton disabled={!canBack} onClick={() => onGo("back")}>
            Back
          </TextButton>
          <TextButton disabled={!canForward} onClick={() => onGo("forward")}>
            Forward
          </TextButton>
        </div>
      )}
      {mark && (
        <p className="flex items-center gap-2 text-xs text-waiting">
          <Icon name="alert" className="flex-none" />
          {mark}
        </p>
      )}
      {refusal && <StateLine kind="error" text={refusal} />}
    </div>
  );
}
