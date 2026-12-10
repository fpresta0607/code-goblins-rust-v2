import { useEffect, useState } from "react";
import { WHATS_NEW } from "../ui/help/help-content";
import { PREFERENCES } from "./preferences";
import { isUnseen, persistSeenVersion, readSeenVersion, releaseNote } from "./whats-new-model";

const RUNNING_NOTE = releaseNote(__APP_VERSION__, WHATS_NEW);

export function useWhatsNew(isHeld: boolean) {
  const [isPending, setIsPending] = useState(() => RUNNING_NOTE !== null && isUnseen(readSeenVersion(PREFERENCES), __APP_VERSION__));
  const [isOpen, setIsOpen] = useState(false);
  const [index, setIndex] = useState(0);
  useEffect(() => {
    if (!isPending || isHeld) return;
    persistSeenVersion(__APP_VERSION__, PREFERENCES);
    setIsPending(false);
    setIsOpen(true);
  }, [isPending, isHeld]);
  return {
    note: RUNNING_NOTE,
    isOpen,
    index,
    showChange: setIndex,
    open: () => {
      setIndex(0);
      setIsOpen(true);
    },
    close: () => setIsOpen(false),
  };
}

export type WhatsNew = ReturnType<typeof useWhatsNew>;
