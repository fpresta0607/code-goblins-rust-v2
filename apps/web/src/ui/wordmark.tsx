import appIcon from "../assets/roster/brand/app-icon-192.png";
import { PixelHeading } from "./pixel-heading";

type WordmarkProps = {
  isCollapsed?: boolean;
  onToggle?: () => void;
};

export function Wordmark({ isCollapsed = false, onToggle }: WordmarkProps) {
  const mark = (
    <>
      <img src={appIcon} alt="" className="size-8 flex-none" />
      {!isCollapsed && (
        <PixelHeading as="span" size="lg">
          Goblins
        </PixelHeading>
      )}
    </>
  );
  if (!onToggle) return <div className="mb-2 flex items-center gap-2 px-2 py-1">{mark}</div>;
  const label = isCollapsed ? "Expand sidebar" : "Collapse sidebar";
  return (
    <button type="button" aria-label={label} aria-expanded={!isCollapsed} title={label} onClick={onToggle} className="mb-2 flex items-center gap-2 rounded-control px-2 py-1">
      {mark}
    </button>
  );
}
