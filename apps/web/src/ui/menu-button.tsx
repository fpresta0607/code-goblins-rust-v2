import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Icon, type IconName } from "../Icon";
import { joinClasses } from "./join-classes";
import { MENU_PANEL_CLASSES } from "./slash-menu";

export type MenuChoice<Id extends string> = { id: Id; label: string; icon?: IconName };

type MenuButtonProps<Id extends string> = {
  label: string;
  choices: readonly MenuChoice<Id>[];
  value: Id;
  onChoose: (id: Id) => void;
  children: ReactNode;
  isTitle?: boolean;
  isActive?: boolean;
};

export function MenuButton<Id extends string>({ label, choices, value, onChoose, children, isTitle = false, isActive = false }: MenuButtonProps<Id>) {
  const [isOpen, setIsOpen] = useState(false);
  const menuId = useId();
  const root = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  const chosen = Math.max(
    0,
    choices.findIndex((choice) => choice.id === value),
  );
  const chosenOnOpen = useRef(chosen);
  chosenOnOpen.current = chosen;

  useEffect(() => {
    if (!isOpen) return;
    items.current[chosenOnOpen.current]?.focus();
    const closeOutside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setIsOpen(false);
    };
    document.addEventListener("pointerdown", closeOutside);
    return () => document.removeEventListener("pointerdown", closeOutside);
  }, [isOpen]);

  const close = () => {
    setIsOpen(false);
    trigger.current?.focus();
  };
  const choose = (id: Id) => {
    close();
    onChoose(id);
  };
  const move = (event: KeyboardEvent<HTMLSpanElement>) => {
    const at = items.current.findIndex((item) => item === document.activeElement);
    const last = choices.length - 1;
    const next = { ArrowDown: at >= last ? 0 : at + 1, ArrowUp: at <= 0 ? last : at - 1, Home: 0, End: last }[event.key];
    if (next !== undefined) {
      event.preventDefault();
      items.current[next]?.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "Tab") {
      setIsOpen(false);
    }
  };

  return (
    <span ref={root} className="relative inline-block max-w-full min-w-0">
      <button
        ref={trigger}
        type="button"
        aria-haspopup="menu"
        aria-expanded={isOpen}
        aria-controls={isOpen ? menuId : undefined}
        aria-label={`${label}: ${choices.find((choice) => choice.id === value)?.label ?? value}`}
        onClick={() => setIsOpen((open) => !open)}
        onKeyDown={(event) => {
          if (event.key !== "ArrowDown" || isOpen) return;
          event.preventDefault();
          setIsOpen(true);
        }}
        className={joinClasses(
          "inline-flex max-w-full items-center gap-2 rounded-control transition-colors hover:bg-tint aria-expanded:bg-tint motion-reduce:transition-none",
          isTitle ? "-ml-2 h-control-md px-2 font-semibold whitespace-nowrap" : "h-control-md flex-none px-2 font-medium whitespace-nowrap",
          isActive && "bg-tint",
        )}
      >
        {children}
        {isTitle && <Icon name="chevron-down" className="flex-none text-muted" />}
      </button>
      {isOpen && (
        <span id={menuId} role="menu" aria-label={label} onKeyDown={move} className={joinClasses(MENU_PANEL_CLASSES, "absolute top-full left-0 z-10 mt-1 grid min-w-max gap-1 font-body text-sm font-normal")}>
          {choices.map((choice, index) => (
            <button
              key={choice.id}
              ref={(item) => {
                items.current[index] = item;
              }}
              type="button"
              role="menuitemradio"
              aria-checked={choice.id === value}
              tabIndex={-1}
              onClick={() => choose(choice.id)}
              className="flex h-control-md items-center gap-2 rounded-control px-2 text-left whitespace-nowrap transition-colors hover:bg-tint focus-visible:bg-tint motion-reduce:transition-none"
            >
              {choice.icon && <Icon name={choice.icon} className="flex-none text-muted" />}
              <span className="flex-1">{choice.label}</span>
              <Icon name="check" className={joinClasses("flex-none text-working", choice.id !== value && "invisible")} />
            </button>
          ))}
        </span>
      )}
    </span>
  );
}
