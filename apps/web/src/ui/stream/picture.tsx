import type { ReactNode } from "react";
import { Icon } from "../../Icon";

type PictureProps = {
  caption: string;
  children: ReactNode;
  onOpen: () => void;
};

export function Picture({ caption, children, onOpen }: PictureProps) {
  return (
    <button type="button" aria-label={`Open ${caption}`} onClick={onOpen} className="grid w-shot max-w-full justify-normal gap-1 rounded-control text-left">
      {children}
      <span className="flex items-center gap-2 text-xs text-muted">
        <Icon name="image" />
        {caption}
      </span>
    </button>
  );
}
