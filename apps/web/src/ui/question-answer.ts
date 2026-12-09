export const OTHER_OPTION_ID = "other";

export function canSendAnswer(selectedId: string | null, otherText: string): boolean {
  if (selectedId === null) return false;
  return selectedId !== OTHER_OPTION_ID || otherText.trim().length > 0;
}
