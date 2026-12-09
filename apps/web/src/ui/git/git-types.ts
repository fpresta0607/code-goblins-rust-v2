export type DiffLine = { tone: "context" | "add" | "remove"; text: string; oldLine: number | null; newLine: number | null } | { tone: "skip"; count: number };

export type ChangeRowView = { path: string; name: string; folder: string; letter: string; word: string; tone: "add" | "remove" | "change"; added?: number; removed?: number };

export type HistoryRowView = { id: string; subject: string; shortId: string; author: string; age: string };

export type NoteView = { id: string; text: string };

export type DeliveryView = { kind: "commit"; branch: string | null } | { kind: "ship"; branch: string } | { kind: "merge" };

export type OutcomeView = { text: string; tone: "muted" | "danger"; url: string | null };

export type FileDiffView = { path: string; lines: readonly DiffLine[]; note: string | null };
