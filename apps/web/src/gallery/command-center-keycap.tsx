import { Keycap } from "../ui/keycap";
import { noop } from "./fixtures";

export function CommandCenterKeycap() {
  return (
    <div>
      <Keycap icon="inbox" count={1} onClick={noop}>
        Command Center
      </Keycap>
    </div>
  );
}
