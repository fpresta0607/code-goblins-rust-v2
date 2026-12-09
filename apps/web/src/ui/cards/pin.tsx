import { joinClasses } from "../join-classes";

type PinProps = { number: number; className?: string };

export function Pin({ number, className }: PinProps) {
  return (
    <span
      role="img"
      aria-label={`Note ${number}`}
      className={joinClasses("inline-grid size-4 flex-none place-items-center bg-waiting text-xs leading-none font-bold text-sunk", className)}
    >
      {number}
    </span>
  );
}
