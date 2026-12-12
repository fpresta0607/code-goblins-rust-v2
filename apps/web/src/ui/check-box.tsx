import { CheckSquare } from "./check-square";

type CheckBoxProps = {
  label: string;
  isChecked: boolean;
  onToggle: () => void;
};

export function CheckBox({ label, isChecked, onToggle }: CheckBoxProps) {
  return (
    <button type="button" role="checkbox" aria-checked={isChecked} aria-label={label} title={label} onClick={onToggle} className="grid size-control-md place-items-center rounded-control hover:bg-tint">
      <CheckSquare isChecked={isChecked} />
    </button>
  );
}
