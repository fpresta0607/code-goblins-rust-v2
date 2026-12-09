import { useCallback, useEffect, useState } from "react";
import { textToCopy, type SelectionPress } from "../copy-selection";

export type CopiedPoint = { x: number; y: number };
export type CopiedNotice = CopiedPoint & { id: number };

const NOT_COPIED_FROM = 'input, textarea, select, [contenteditable], canvas, [role="application"], .xterm, [data-tile-id] > header, [data-picture]';

const isCopiedFrom = (target: EventTarget | null) => target instanceof Element && target.closest(NOT_COPIED_FROM) === null;

async function writeClipboard(text: string): Promise<boolean> {
  if (!navigator.clipboard) return document.execCommand("copy");
  return navigator.clipboard.writeText(text).then(
    () => true,
    () => false,
  );
}

export function useCopyOnSelect() {
  const [notice, setNotice] = useState<CopiedNotice | null>(null);

  const copy = useCallback(async (text: string, at: CopiedPoint) => {
    if (await writeClipboard(text)) setNotice((current) => ({ id: (current?.id ?? 0) + 1, ...at }));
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
      if (text !== null) void copy(text, { x: event.clientX, y: event.clientY });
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
