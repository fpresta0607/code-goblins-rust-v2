import { Icon } from "../../Icon";

type FolderRowProps = { name: string; isRepository: boolean; autoFocus?: boolean; onOpen: () => void };

export function FolderRow({ name, isRepository, autoFocus, onOpen }: FolderRowProps) {
  return (
    <button type="button" autoFocus={autoFocus} onClick={onOpen} className="flex min-h-control-md w-full items-center gap-3 rounded-control px-2 py-1 text-left transition-colors hover:bg-tint motion-reduce:transition-none">
      <Icon name="folder" className="flex-none text-muted" />
      <span className="min-w-0 flex-1 wrap-anywhere">{name}</span>
      {isRepository && (
        <span role="img" aria-label="repository" className="flex flex-none text-muted">
          <Icon name="repo" />
        </span>
      )}
    </button>
  );
}
