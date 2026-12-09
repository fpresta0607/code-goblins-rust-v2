import type { ReactNode } from "react";
import { Icon, type IconName } from "../../Icon";
import { HarnessMark } from "../harness-mark";

export type CardFact = { text: ReactNode; tone?: "working" | "waiting" | "danger" } & ({ icon: IconName; harness?: never } | { harness: string; icon?: never });

const TONE_CLASSES = { working: "text-working", waiting: "text-waiting", danger: "text-danger" } as const;

export function FactList({ facts }: { facts: readonly CardFact[] }) {
  return (
    <ul className="grid gap-1 text-muted">
      {facts.map((fact, index) => (
        <li key={index} className={`flex items-center gap-2 ${fact.tone ? TONE_CLASSES[fact.tone] : ""}`}>
          {fact.icon ? <Icon name={fact.icon} /> : <HarnessMark harness={fact.harness} />}
          {fact.text}
        </li>
      ))}
    </ul>
  );
}
