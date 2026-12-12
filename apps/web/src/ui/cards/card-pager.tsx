import { pagerTarget, pagerText } from "../card-pager";
import { IconButton } from "../icon-button";

type CardPagerProps = {
  index: number;
  total: number;
  onChange: (index: number) => void;
};

export function CardPager({ index, total, onChange }: CardPagerProps) {
  return (
    <>
      <IconButton data-pager="" icon="back" label="Previous card" disabled={index === 0} onClick={() => onChange(pagerTarget(index, total, -1))} />
      <span className="px-2 font-semibold whitespace-nowrap">{pagerText(index, total)}</span>
      <IconButton data-pager="" icon="next" label="Next card" disabled={index === total - 1} onClick={() => onChange(pagerTarget(index, total, 1))} />
    </>
  );
}
