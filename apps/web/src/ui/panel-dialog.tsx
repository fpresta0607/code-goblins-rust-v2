import { useLayoutEffect, useRef, type HTMLAttributes, type ReactNode } from "react";

const FOCUSABLE = "button:not(:disabled), input:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex='-1'])";

type PanelDialogProps = Pick<HTMLAttributes<HTMLDialogElement>, "data-feature"> & {
  label: string;
  isFullScreen: boolean;
  isSpotlight?: boolean;
  children: ReactNode;
  onClose: () => void;
};

export function PanelDialog({ label, isFullScreen, isSpotlight, children, onClose, "data-feature": feature }: PanelDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = dialogRef.current;
    const opener = document.activeElement;
    dialog?.showModal();
    return () => {
      if (dialog?.open) dialog.close();
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, []);
  return (
    <dialog
      ref={dialogRef}
      aria-label={label}
      data-feature={feature}
      data-full={isFullScreen ? "" : undefined}
      className={isSpotlight ? "tour-dialog" : "panel-dialog"}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Tab") return;
        const focusable = [...event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((element) => element.getClientRects().length > 0);
        const edge = event.shiftKey ? focusable.at(0) : focusable.at(-1);
        if (!edge || document.activeElement !== edge) return;
        event.preventDefault();
        (event.shiftKey ? focusable.at(-1) : focusable.at(0))?.focus();
      }}
    >
      {children}
    </dialog>
  );
}
