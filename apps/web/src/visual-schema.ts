/** Bounded declarative artifacts embedded in assistant Markdown.
 * No generated HTML, CSS, JavaScript, URLs, tool calls or execution.
 * The renderer constructs only application-owned elements.
 */
export const MAX_WIDGET_BYTES = 24_576;
export const MAX_WIDGETS = 8;
const MAX_TEXT = 180;
export type Point = { x: number; y: number };
export type Widget =
  | { version: 1; kind: "metrics"; title: string; items: { label: string; value: string; note?: string }[] }
  | { version: 1; kind: "bar" | "line"; title: string; unit: string; items: { label: string; value: number }[] }
  | { version: 1; kind: "diagram"; title: string; nodes: { id: string; label: string; x: number; y: number }[]; edges: { from: string; to: string }[] }
  | { version: 1; kind: "drawing"; title: string; strokes: { points: Point[]; tone: "accent" | "muted" | "warning" }[] }
  | { version: 1; kind: "checklist"; title: string; items: { label: string; done: boolean }[] }
  | { version: 1; kind: "choice"; title: string; options: string[] };
type RecordValue = Record<string, unknown>;
function record(v: unknown, allowed: string[]): RecordValue {
  if (v === null || typeof v !== "object" || Array.isArray(v)) throw Error("Expected object");
  const obj = v as RecordValue;
  if (Object.keys(obj).some(k => !allowed.includes(k))) throw Error("Unexpected field");
  return obj;
}
function text(v: unknown, limit = MAX_TEXT): string {
  if (typeof v !== "string" || !v.trim() || v.length > limit || /[\u0000-\u001f\u007f]/.test(v)) throw Error("Invalid text");
  return v;
}
function array(v: unknown, max: number): unknown[] {
  if (!Array.isArray(v) || v.length < 1 || v.length > max) throw Error("Invalid item count");
  return v;
}
function number(v: unknown, min: number, max: number): number {
  if (typeof v !== "number" || !Number.isFinite(v) || v < min || v > max) throw Error("Invalid number");
  return v;
}
function id(v: unknown): string {
  const s = text(v, 32);
  if (!/^[a-zA-Z0-9_-]+$/.test(s)) throw Error("Invalid node ID");
  return s;
}
export function parseWidget(raw: string): Widget {
  if (new TextEncoder().encode(raw).length > MAX_WIDGET_BYTES) throw Error("Widget exceeds size limit");
  const value: unknown = JSON.parse(raw);
  const obj = record(value, ["version", "kind", "title", "items", "unit", "nodes", "edges", "strokes", "options"]);
  if (obj.version !== 1) throw Error("Unsupported widget version");
  const title = text(obj.title, 96);
  const common = { version: 1 as const, title };
  const exact = (...keys: string[]) => record(obj, ["version", "kind", "title", ...keys]);
  switch (obj.kind) {
    case "metrics":
      exact("items");
      return { ...common, kind: "metrics", items: array(obj.items, 8).map(v => {
        const o = record(v, ["label", "value", "note"]);
        return { label: text(o.label, 64), value: text(o.value, 64), ...(o.note === undefined ? {} : { note: text(o.note) }) };
      }) };
    case "bar":
    case "line":
      exact("items", "unit");
      return { ...common, kind: obj.kind, unit: text(obj.unit, 32), items: array(obj.items, 32).map(v => {
        const o = record(v, ["label", "value"]);
        return { label: text(o.label, 48), value: number(o.value, -1e12, 1e12) };
      }) };
    case "diagram": {
      exact("nodes", "edges");
      const nodes = array(obj.nodes, 24).map(v => {
        const o = record(v, ["id", "label", "x", "y"]);
        return { id: id(o.id), label: text(o.label, 48), x: number(o.x, 0, 100), y: number(o.y, 0, 100) };
      });
      const ids = new Set(nodes.map(n => n.id));
      if (ids.size !== nodes.length) throw Error("Duplicate node ID");
      if (!Array.isArray(obj.edges) || obj.edges.length > 48) throw Error("Invalid edge count");
      const edges = obj.edges.map(v => {
        const o = record(v, ["from", "to"]);
        const from = id(o.from), to = id(o.to);
        if (!ids.has(from) || !ids.has(to) || from === to) throw Error("Invalid edge endpoints");
        return { from, to };
      });
      return { ...common, kind: "diagram", nodes, edges };
    }
    case "drawing": {
      exact("strokes");
      let total = 0;
      const strokes = array(obj.strokes, 32).map(v => {
        const o = record(v, ["points", "tone"]);
        const tone = o.tone;
        if (tone !== "accent" && tone !== "muted" && tone !== "warning") throw Error("Invalid stroke tone");
        const points = array(o.points, 128).map(p => {
          const q = record(p, ["x", "y"]);
          return { x: number(q.x, 0, 100), y: number(q.y, 0, 100) };
        });
        total += points.length;
        if (total > 512) throw Error("Drawing exceeds point limit");
        return { points, tone } as { points: Point[]; tone: "accent" | "muted" | "warning" };
      });
      return { ...common, kind: "drawing", strokes };
    }
    case "checklist":
      exact("items");
      return { ...common, kind: "checklist", items: array(obj.items, 24).map(v => {
        const o = record(v, ["label", "done"]);
        if (typeof o.done !== "boolean") throw Error("Invalid checklist state");
        return { label: text(o.label), done: o.done };
      }) };
    case "choice": {
      exact("options");
      const options = array(obj.options, 6).map(v => text(v));
      if (new Set(options).size !== options.length) throw Error("Duplicate choice");
      return { ...common, kind: "choice", options };
    }
    default: throw Error("Unsupported widget kind");
  }
}
export type ChatPart =
  | { kind: "markdown"; text: string }
  | { kind: "widget"; raw: string; widget: Widget }
  | { kind: "invalid"; raw: string }
  | { kind: "pending" };
/** Recognize only dedicated, complete fenced blocks, not inline snippets or
 * ordinary code fences. Pending blocks never create interactive controls.
 */
export function visualParts(source: string, streaming: boolean): ChatPart[] {
  const parts: ChatPart[] = [];
  let prose: string[] = [];
  let fence: { char: string; size: number; widget: boolean; lines: string[] } | undefined;
  let count = 0;
  const flush = () => {
    if (prose.length) parts.push({ kind: "markdown", text: prose.join("\n") });
    prose = [];
  };
  for (const line of source.split("\n")) {
    if (!fence) {
      const m = /^( {0,3})(\x60{3,}|~{3,})(.*)$/.exec(line);
      if (!m) { prose.push(line); continue; }
      const widget = m[2][0] === "\x60" && m[3].trim() === "goblin-ui";
      if (widget) flush(); else prose.push(line);
      fence = { char: m[2][0], size: m[2].length, widget, lines: [] };
      continue;
    }
    const close = /^( {0,3})(\x60{3,}|~{3,})[ \t]*$/.exec(line);
    if (close && close[2][0] === fence.char && close[2].length >= fence.size) {
      if (fence.widget) {
        const raw = fence.lines.join("\n");
        try {
          if (++count > MAX_WIDGETS) throw Error("Widget limit");
          parts.push({ kind: "widget", raw, widget: parseWidget(raw) });
        } catch { parts.push({ kind: "invalid", raw: raw.slice(0, MAX_WIDGET_BYTES) }); }
      } else prose.push(line);
      fence = undefined;
    } else if (fence.widget) fence.lines.push(line);
    else prose.push(line);
  }
  if (fence?.widget) {
    const raw = fence.lines.join("\n");
    parts.push(streaming ? { kind: "pending" } : { kind: "invalid", raw: raw.slice(0, MAX_WIDGET_BYTES) });
  }
  flush();
  return parts;
}
export function visualInstruction(prompt: string): string {
  return prompt + "\n\nPresent the answer with explanatory Markdown and optionally up to 8 fenced goblin-ui JSON blocks. Each block is one version:1 object with kind and title. Allowed forms: metrics items[{label,value,note?}] (strings); bar or line with unit and items[{label,value}] (numeric values); diagram with nodes[{id,label,x,y}] and edges[{from,to}]; drawing with strokes[{tone,points:[{x,y}]}] (coordinates 0-100; tone accent, muted or warning); checklist items[{label,done}] (boolean); choice options[string]. Use real data or label illustrative data clearly. No HTML, URLs, scripts, or tool actions in widgets. Choices only prepare an editable user reply. Keep each block under 24 KiB.";
}


/** A target is stable within an immutable question. Never address live DOM IDs. */
export interface AnnotationTarget {
  target: string;
  label: string;
}
export function annotationTargets(part: ChatPart, index: number): AnnotationTarget[] {
  const base = "part:" + index;
  if (part.kind === "markdown") return [{target: base, label: "Text / code block " + (index + 1)}];
  if (part.kind !== "widget") return [];
  const widget = part.widget;
  const targets: AnnotationTarget[] = [{target: base, label: widget.title}];
  const add = (suffix: string, label: string) => targets.push({target: base + ":" + suffix, label: widget.title + " / " + label});
  switch (widget.kind) {
    case "metrics":
    case "bar":
    case "line":
    case "checklist":
      widget.items.forEach((item, i) => add("item:" + i, item.label));
      break;
    case "diagram":
      widget.nodes.forEach(node => add("node:" + node.id, node.label));
      widget.edges.forEach((edge, i) => add("edge:" + i, (widget.nodes.find(n => n.id === edge.from)?.label || edge.from) + " → " + (widget.nodes.find(n => n.id === edge.to)?.label || edge.to)));
      break;
    case "drawing":
      widget.strokes.forEach((_, i) => add("stroke:" + i, "Stroke " + (i + 1)));
      break;
    case "choice":
      widget.options.forEach((option, i) => add("option:" + i, option));
      break;
  }
  return targets;
}
