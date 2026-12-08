import type { ReactNode } from "react";
import { Pin } from "./pin";

type MarkedPictureProps = {
  pin: number;
  children: ReactNode;
};

export function MarkedPicture({ pin, children }: MarkedPictureProps) {
  return (
    <div className="relative w-shot max-w-full">
      {children}
      <Pin number={pin} className="absolute top-3/5 left-2/5" />
    </div>
  );
}
