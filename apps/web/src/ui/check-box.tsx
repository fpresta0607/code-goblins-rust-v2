import { CheckSquare } from "./check-square";

type CheckBoxProps = {
  /** Read out as the box's name. The name on screen is beside it. */
  label: string;
  isChecked: boolean;
  onToggle: () => void;
};

/** A checkbox on its own, as the control of a setting row. */
export function CheckBox({ label, isChecked, onToggle }: CheckBoxProps) {
  return (
    <button type="button" role="checkbox" aria-checked={isChecked} aria-label={label} onClick={onToggle} className="grid size-control-md place-items-center rounded-control transition-colors hover:bg-tint motion-reduce:transition-none">
      <CheckSquare isChecked={isChecked} />
    </button>
  );
}
