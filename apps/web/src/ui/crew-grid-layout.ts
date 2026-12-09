export const PHONE_COLUMNS = 2;

export function crewColumns(roomWidth: number, squareWidth: number, gap: number, isPhone: boolean): number {
  if (isPhone) return PHONE_COLUMNS;
  return Math.max(1, Math.floor((roomWidth + gap) / (squareWidth + gap)));
}

export function nextSquare(index: number, key: string, columns: number, count: number): number | null {
  const last = count - 1;
  switch (key) {
    case "ArrowLeft":
      return Math.max(0, index - 1);
    case "ArrowRight":
      return Math.min(last, index + 1);
    case "ArrowUp":
      return index - columns >= 0 ? index - columns : index;
    case "ArrowDown":
      return index + columns <= last ? index + columns : index;
    case "Home":
      return 0;
    case "End":
      return last;
    default:
      return null;
  }
}
