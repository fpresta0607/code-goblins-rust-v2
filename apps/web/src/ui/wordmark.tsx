import appIcon from "../assets/roster/brand/app-icon-192.png";
import { PixelHeading } from "./pixel-heading";

export function Wordmark({ isCollapsed = false }: { isCollapsed?: boolean }) {
  return (
    <div className="mb-2 flex items-center gap-2 px-2 py-1">
      <img src={appIcon} alt="" className="size-8 flex-none" />
      {!isCollapsed && (
        <PixelHeading as="span" size="lg">
          Goblins
        </PixelHeading>
      )}
    </div>
  );
}
