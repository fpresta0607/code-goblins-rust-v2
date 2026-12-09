import { useCallback, useEffect, useState } from "react";
import { textToCopy, type SelectionPress } from "../copy-selection";

export type CopiedPoint = { x: number; y: number };
export type CopiedNotice = CopiedPoint & { id: number; isCopied: boolean };

const NOT_COPIED_FROM = 'input, textarea, select, [contenteditable], canvas, [role="application"], .xterm, [data-tile-id] > header, [data-picture]';

const isCopiedFrom = (target: EventTarget | null) => target instanceof Element && target.closest(NOT_COPIED_FROM) === null;

function copyInsideTheRelease(text: string): boolean {
  let isWritten = false;
  const write = (event: ClipboardEvent) => {
    if (!event.clipboardData) return;
    event.clipboardData.setData("text/plain", text);
    event.preventDefault();
    event.stopImmediatePropagation();
    isWritten = true;
  };
  document.addEventListener("copy", write, true);
  const isCopied = document.execCommand("copy");
  document.removeEventListener("copy", write, true);
  return isCopied && isWritten;
}

export function useCopyOnSelect() {
  const [notice, setNotice] = useState<CopiedNotice | null>(null);

  const copy = useCallback((text: string, at: CopiedPoint) => {
    const isCopied = copyInsideTheRelease(text);
    setNotice((current) => ({ id: (current?.id ?? 0) + 1, ...at, isCopied }));
  }, []);

  useEffect(() => {
    let press: SelectionPress | null = null;
    const selected = () => document.getSelection()?.toString() ?? "";
    const down = (event: PointerEvent) => {
      press = event.button === 0 && isCopiedFrom(event.target) ? { selectedBefore: selected(), hasSelected: false } : null;
    };
    const change = () => {
      if (press) press.hasSelected = true;
    };
    const up = (event: PointerEvent) => {
      const text = textToCopy(press, selected(), isCopiedFrom(document.activeElement));
      press = null;
      if (text !== null) copy(text, { x: event.clientX, y: event.clientY });
    };
    document.addEventListener("pointerdown", down, true);
    document.addEventListener("selectionchange", change);
    document.addEventListener("pointerup", up, true);
    return () => {
      document.removeEventListener("pointerdown", down, true);
      document.removeEventListener("selectionchange", change);
      document.removeEventListener("pointerup", up, true);
    };
  }, [copy]);

  return { notice, copy, clearNotice: useCallback(() => setNotice(null), []) };
}
