import { joinClasses } from "../join-classes";
import { Pin } from "./pin";

type NoteNumberProps = {
  number: number;
  isFocused?: boolean;
  isAtCorner?: boolean;
  onPress?: () => void;
  className?: string;
};

export function NoteNumber({ number, isFocused = false, isAtCorner = false, onPress, className }: NoteNumberProps) {
  const pin = <Pin number={number} className={joinClasses(isFocused && "outline-2 outline-offset-1 outline-focus")} />;
  if (!onPress) return <span className={joinClasses("grid", className)}>{pin}</span>;
  return (
    <button
      type="button"
      aria-label={`Note ${number}`}
      aria-current={isFocused ? "true" : undefined}
      onClick={onPress}
      className={joinClasses("grid", isAtCorner ? "content-end justify-start" : "place-content-center", className)}
    >
      {pin}
    </button>
  );
}
