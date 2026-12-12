import { z } from "zod";

export function boundedRecord<Item extends z.ZodTypeAny>(item: Item, maximum: number) {
  return z
    .custom<Record<string, unknown>>((value) => {
      if (!value || typeof value !== "object" || Array.isArray(value)) return false;
      let count = 0;
      for (const key in value) {
        if (Object.hasOwn(value, key) && ++count > maximum) return false;
      }
      return true;
    })
    .pipe(z.record(item));
}
