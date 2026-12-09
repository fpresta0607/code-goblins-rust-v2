export type SelectionPress = { selectedBefore: string; hasSelected: boolean };

export function textToCopy(press: SelectionPress | null, selectedAfter: string, isInText: boolean): string | null {
  if (!press || !isInText || !selectedAfter.trim()) return null;
  return press.hasSelected || selectedAfter !== press.selectedBefore ? selectedAfter : null;
}
