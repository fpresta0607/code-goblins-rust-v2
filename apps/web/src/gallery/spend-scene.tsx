import type { SpendCard as SpendOwnerCard } from "../owner-cards-api";
import { SpendCard } from "../ui/cards/spend-card";
import { Wall } from "../ui/wall";
import { noop } from "./fixtures";
import { WorkChat } from "./work-chat";

const PRICED: SpendOwnerCard = {
  kind: "spend",
  id: "spend-1",
  task_id: "shop-rate-limit",
  quest: "Add rate limiting to the shop API",
  chat_id: "pip-chat",
  agent_id: "pi-acp",
  agent_name: "Pi",
  provider: "openrouter",
  provider_name: "OpenRouter",
  model: "z-ai/glm-5.4",
  model_name: "GLM 5.4",
  input_price: 1.4,
  output_price: 4.4,
  price_list: { source: "OpenRouter's public model list", dated_ms: Date.UTC(2026, 11, 8), currency: "USD" },
  created_at_ms: Date.UTC(2026, 11, 11, 9),
};

const UNPRICED: SpendOwnerCard = { ...PRICED, id: "spend-2", model: "acme/new-model", model_name: undefined, input_price: undefined, output_price: undefined, price_list: undefined };

export function SpendScene() {
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold text-muted">Spend warning</h3>
      <div data-scene="spend" className="relative isolate grid h-scene overflow-hidden rounded-surface bg-canvas ring-1 ring-divider">
        <Wall scene="working" isVeiled />
        <WorkChat
          prompt="Add rate limiting to the shop API"
          reply="Before Pi starts: your Claude plan has hit its limit until Thursday 09:00, so its next stage would run on your OpenRouter key, which is charged per use. A card waits in your Command Center with the model and its price per million tokens. I cannot allow it for you, so it stays yours to press."
        />
      </div>
      <div data-scene="spend-cards" className="grid grid-cols-2 items-start gap-6 rounded-surface p-6 ring-1 ring-divider">
        <SpendCard persona="builder" title="Pip" meta="2m" card={PRICED} onAllow={noop} onDecline={noop} />
        <SpendCard persona="builder" title="Pip" meta="2m" card={UNPRICED} pager={{ position: 1, total: 2, onPositionChange: noop }} onAllow={noop} onDecline={noop} />
      </div>
    </div>
  );
}
