import type { ReactNode } from "react";
import { HarnessMark } from "../harness-mark";

type AccountLineProps = {
  harness: string;
  name: string;
  detail: string;
  children?: ReactNode;
};

export function AccountLine({ harness, name, detail, children }: AccountLineProps) {
  return (
    <div className="flex min-h-control-lg items-center gap-3">
      <HarnessMark harness={harness} className="mx-1 size-icon-lg" />
      <span>
        <span className="block leading-snug font-semibold">{name}</span>
        <span className="block text-xs text-muted">{detail}</span>
      </span>
      <span className="flex-1" />
      {children}
    </div>
  );
}
