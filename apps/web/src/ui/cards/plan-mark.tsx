import { Pin } from "./pin";

type PlanMarkProps = { text: string; pin: number };

export function PlanMark({ text, pin }: PlanMarkProps) {
  return (
    <>
      <mark className="bg-waiting/30 text-inherit">{text}</mark>
      <Pin number={pin} className="mx-1 align-text-top" />
    </>
  );
}
