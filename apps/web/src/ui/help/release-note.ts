import type { ReleaseNote } from "./help-content.ts";

const RELEASE_DATE = new Intl.DateTimeFormat("en-US", { dateStyle: "long", timeZone: "UTC" });

export function notePages(note: ReleaseNote): number {
  return note.changes.length + (note.next.length > 0 ? 1 : 0);
}

export function releaseDate(date: string): string {
  return RELEASE_DATE.format(new Date(`${date}T00:00:00Z`));
}
