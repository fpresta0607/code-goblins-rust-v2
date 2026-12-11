import type { SpendCard as SpendOwnerCard } from "../../owner-cards-api";
import { DialogueFrame } from "../dialogue-frame";
import { formatDay, formatMoney } from "../figure-format";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CardPager } from "./card-pager";
import { FactList, type CardFact } from "./fact-list";

type SpendCardProps = {
  persona: string;
  title: string;
  meta?: string;
  card: SpendOwnerCard;
  pager?: { position: number; total: number; onPositionChange: (position: number) => void };
  isBusy?: boolean;
  onAllow: () => void;
  onDecline: () => void;
};

export function spendPrice(card: SpendOwnerCard): string | null {
  const { input_price: input, output_price: output, price_list: list } = card;
  if (input === undefined || output === undefined || list === undefined) return null;
  return `${formatMoney(input, list.currency)} in and ${formatMoney(output, list.currency)} out per million tokens, ${list.source}, ${formatDay(list.dated_ms)}`;
}

function spendFacts(card: SpendOwnerCard): CardFact[] {
  const model = card.model_name ?? card.model ?? "the agent's own choice of model";
  const price = spendPrice(card);
  return [
    { icon: "key", text: <bdi className="min-w-0 font-semibold wrap-anywhere">{card.provider_name}</bdi> },
    { icon: "task", text: <bdi className="min-w-0 wrap-anywhere">{card.quest}</bdi> },
    { icon: price ? "gauge" : "warning", tone: price ? undefined : "waiting", text: <bdi className="min-w-0 wrap-anywhere">{`${model}, ${price ?? "price unknown"}`}</bdi> },
    { icon: "shield", text: "Allow covers this stage only" },
  ];
}

/** A goblin's stage about to start on a key its provider charges per use. Only a press here allows it, once. */
export function SpendCard({ persona, title, meta, card, pager, isBusy = false, onAllow, onDecline }: SpendCardProps) {
  return (
    <DialogueFrame data-feature="spend-card">
      <CardHeader persona={persona} state="waiting" title={title} meta={meta} />
      <p className="max-w-measure">{`${card.agent_name} would start on your ${card.provider_name} key, which ${card.provider_name} charges for every token.`}</p>
      <FactList facts={spendFacts(card)} />
      <CardFoot>
        {pager && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <TextButton disabled={isBusy} onClick={onDecline}>
          Decline
        </TextButton>
        <span className="flex-1" />
        <Keycap icon="check" disabled={isBusy} onClick={onAllow}>
          Allow
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
