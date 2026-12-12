import { z } from "zod";

export function boundedArray<Item extends z.ZodTypeAny>(item: Item, maximum: number, minimum = 0) {
  return z
    .custom<unknown[]>((value) => Array.isArray(value) && value.length <= maximum)
    .pipe(z.array(item).min(minimum).max(maximum));
}
