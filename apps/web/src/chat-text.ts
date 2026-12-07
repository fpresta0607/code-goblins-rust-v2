/** Final provider messages replace draft deltas; tool output is never assistant prose. */
export function assistantText(
  events: readonly { kind: string; text?: string | null }[],
): string {
  let text = "";
  for (const event of events) {
    if (event.kind === "text_delta") text += event.text || "";
    if (event.kind === "message") text = event.text || "";
  }
  return text;
}
