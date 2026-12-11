import { UserMessage } from "../ui/stream/user-message";
import { Wall } from "../ui/wall";
import { WorkChat } from "./work-chat";

export function SpendScene() {
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold text-muted">Spend warning</h3>
      <div data-scene="spend" className="relative isolate grid h-scene overflow-hidden rounded-surface bg-canvas ring-1 ring-divider">
        <Wall scene="working" isVeiled />
        <WorkChat
          prompt="Add rate limiting to the shop API"
          reply="Before I start: your Claude plan has hit its limit until Thursday 09:00, so Pip would run on your OpenRouter key, which is charged per use. Pip would use GLM 5.4 at $1.40 in and $4.40 out per million tokens, from the public model list of December 8, 2026. Shall I spend on it this month, or wait for the plan to reset?"
        >
          <UserMessage>Yes, spend on it this month</UserMessage>
          <p className="max-w-measure">Recorded your yes for December. Pip starts on the shop API now.</p>
        </WorkChat>
      </div>
    </div>
  );
}
