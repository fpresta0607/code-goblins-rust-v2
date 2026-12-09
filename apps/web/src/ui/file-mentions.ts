import type { SlashItem } from "./slash-menu";

export const MENTION_LIMIT = 50;

export type MentionToken = { start: number; end: number; query: string };

const MENTION_START = /(?:^|\s)@/;
const MENTION_BEFORE_CARET = /(?:^|\s)@([^\s@]*)$/;
const WORD_AFTER_CARET = /^\S*/;

const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);
const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));

export function hasMentionStart(text: string): boolean {
  return MENTION_START.test(text);
}

export function mentionAt(text: string, caret: number): MentionToken | null {
  const typed = MENTION_BEFORE_CARET.exec(text.slice(0, caret))?.[1];
  if (typed === undefined) return null;
  const rest = WORD_AFTER_CARET.exec(text.slice(caret))?.[0] ?? "";
  return { start: caret - typed.length - 1, end: caret + rest.length, query: typed.toLowerCase() };
}

export function mentionItems(paths: readonly string[], query: string): SlashItem[] {
  const isNamed = (path: string) => fileName(path).toLowerCase().startsWith(query);
  const named = paths.filter(isNamed);
  const containing = paths.filter((path) => !isNamed(path) && path.toLowerCase().includes(query));
  return [...named, ...containing].slice(0, MENTION_LIMIT).map((path) => ({ id: path, icon: "file", name: fileName(path), detail: folderOf(path) }));
}

export function insertMention(text: string, token: MentionToken, path: string): { text: string; caret: number } {
  const after = text.slice(token.end);
  const mention = /^\s/.test(after) ? `@${path}` : `@${path} `;
  return { text: `${text.slice(0, token.start)}${mention}${after}`, caret: token.start + mention.length };
}
