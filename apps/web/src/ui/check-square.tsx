import { Icon } from "../Icon";
import { joinClasses } from "./join-classes";

/** The box a checkbox draws, ticked or empty. */
export function CheckSquare({ isChecked }: { isChecked: boolean }) {
  return (
    <span className={joinClasses("grid size-4 flex-none place-items-center ring-2 ring-inset", isChecked ? "bg-action text-on-action ring-action" : "ring-muted")}>
      {isChecked && <Icon name="check" className="size-3 stroke-3" />}
    </span>
  );
}
