import { CheckSquare } from "./check-square";

type CheckBoxProps = {
  label: string;
  isChecked: boolean;
  onToggle: () => void;
};

export function CheckBox({ label, isChecked, onToggle }: CheckBoxProps) {
  return (
    <button type="button" role="checkbox" aria-checked={isChecked} aria-label={label} onClick={onToggle} className="grid size-control-md place-items-center rounded-control transition-colors hover:bg-tint motion-reduce:transition-none">
      <CheckSquare isChecked={isChecked} />
    </button>
  );
}
