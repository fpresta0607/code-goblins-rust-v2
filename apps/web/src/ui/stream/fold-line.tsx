import { Icon, type IconName } from "../../Icon";

type FoldLineProps = {
  label: string;
  icon?: IconName;
  hasMark?: boolean;
  onClick: () => void;
};

export function FoldLine({ label, icon, hasMark = false, onClick }: FoldLineProps) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex w-fit items-center gap-2 rounded-control py-1 pr-2 text-sm text-muted transition-colors hover:text-text motion-reduce:transition-none"
    >
      {icon && <Icon name={icon} />}
      {hasMark && <span className="size-2 flex-none bg-action" />}
      {label}
    </button>
  );
}
