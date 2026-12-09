import { Icon } from "../Icon";

export function PageSample() {
  return (
    <span className="grid content-start gap-2 rounded-control bg-sunk p-4 text-xs leading-normal text-text">
      <span className="font-semibold text-muted">Atlas</span>
      <span className="text-md font-semibold">Welcome back, Dana</span>
      <span className="flex items-center gap-2 font-semibold text-working">
        <Icon name="check" />
        Session renewed
      </span>
      <span className="flex justify-between border-t border-divider pt-2">
        <span>Open invoices</span>
        <span>12</span>
      </span>
      <span className="flex justify-between border-t border-divider pt-2">
        <span>Exports today</span>
        <span>3</span>
      </span>
    </span>
  );
}
