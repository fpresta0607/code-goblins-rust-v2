import { useEffect, useState } from "react";
import { WHATS_NEW } from "../ui/help/help-content";
import { PREFERENCES } from "./preferences";
import { isUpdate, persistSeenVersion, readSeenVersion, releaseNote } from "./whats-new-model";

const RUNNING_NOTE = releaseNote(__APP_VERSION__, WHATS_NEW);

export function useWhatsNew() {
  const [isOpen, setIsOpen] = useState(() => RUNNING_NOTE !== null && isUpdate(readSeenVersion(PREFERENCES), __APP_VERSION__));
  const [index, setIndex] = useState(0);
  useEffect(() => persistSeenVersion(__APP_VERSION__, PREFERENCES), []);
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
