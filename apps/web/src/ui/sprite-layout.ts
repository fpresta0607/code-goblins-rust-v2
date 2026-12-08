export const SPRITE_COLUMNS = 11;
export const SPRITE_ROWS = 8;
export const DITHER_STEP_MS = 69;

export type SpriteCell = { kind: "empty" } | { kind: "skin"; delay: number } | { kind: "visor" };

// The 4 by 4 Bayer matrix: a skin cell lights in the order of its position.
const BAYER = [
  [0, 8, 2, 10],
  [12, 4, 14, 6],
  [3, 11, 1, 9],
  [15, 7, 13, 5],
] as const;

// s is skin, v is the visor, a dot is empty.
const FACE = ["....sss....", "...sssss...", "ss.sssss.ss", ".sssssssss.", "..svvvvvs..", "..svvvvvs..", "..svvvvvs..", "...sssss..."] as const;

export function spriteCells(): readonly SpriteCell[] {
  return FACE.flatMap((row, rowIndex) =>
    [...row].map((mark, columnIndex): SpriteCell => {
      if (mark === "s") return { kind: "skin", delay: BAYER[rowIndex % 4][columnIndex % 4] };
      return mark === "v" ? { kind: "visor" } : { kind: "empty" };
    }),
  );
}
