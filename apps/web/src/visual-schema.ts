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
  | { version: 1; kind: "choice"; title: string; options: string[] }
  | { version: 1; kind: "table"; title: string; columns: string[]; rows: string[][] }
  | { version: 1; kind: "diff"; title: string; path: string; lines: { tone: "context" | "add" | "remove"; text: string }[] }
  | { version: 1; kind: "image"; title: string; path: string; sha256: string };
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
function projectPath(value: unknown): string {
  const path = text(value, 512);
  if (path.includes("\\") || path.includes(":") || path.split("/").some(p => !p || p === "." || p === "..")) throw Error("Expected project-relative path");
  return path;
}
export function parseWidget(raw: string): Widget {
  if (new TextEncoder().encode(raw).length > MAX_WIDGET_BYTES) throw Error("Widget exceeds size limit");
  const value: unknown = JSON.parse(raw);
  const obj = record(value, ["version", "kind", "title", "items", "unit", "nodes", "edges", "strokes", "options", "columns", "rows", "path", "lines", "sha256"]);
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
    case "table": {
      exact("columns", "rows");
      const columns = array(obj.columns, 8).map(v => text(v, 64));
      if (new Set(columns).size !== columns.length) throw Error("Duplicate column");
      const rows = array(obj.rows, 30).map(row => {
        const cells = array(row, columns.length);
        if (cells.length !== columns.length) throw Error("Invalid row width");
        return cells.map(cell => cell === "" ? "" : text(cell, 180));
      });
      return { ...common, kind: "table", columns, rows };
    }
    case "diff": {
      exact("path", "lines");
      const path = projectPath(obj.path);
      const lines = array(obj.lines, 96).map(v => {
        const line = record(v, ["tone", "text"]);
        if (line.tone !== "context" && line.tone !== "add" && line.tone !== "remove") throw Error("Invalid diff tone");
        const value = line.text;
        if (typeof value !== "string" || value.length > 512 || /[\u0000-\u0008\u000a-\u001f\u007f]/.test(value)) throw Error("Invalid diff text");
        return { tone: line.tone, text: value } as { tone: "context" | "add" | "remove"; text: string };
      });
      return { ...common, kind: "diff", path, lines };
    }
    case "image": {
      exact("path", "sha256");
      const path = projectPath(obj.path);
      if (!/\.(png|jpe?g)$/i.test(path)) throw Error("Unsupported raster path");
      if (typeof obj.sha256 !== "string" || !/^[a-f0-9]{64}$/.test(obj.sha256)) throw Error("Invalid image digest");
      return { ...common, kind: "image", path, sha256: obj.sha256 };
    }
    default: throw Error("Unsupported widget kind");
  }
}
export type ChatPart =
  | { kind: "markdown"; text: string }
  | { kind: "widget"; raw: string; widget: Widget }
  | { kind: "a2ui"; raw: string }
  | { kind: "invalid"; raw: string }
  | { kind: "pending" };
export type ProducedPart = { kind: "widget"; widget: Widget } | { kind: "a2ui"; raw: string } | { kind: "invalid" };
export function producedPart(part: ChatPart): ProducedPart | null {
  if (part.kind === "widget") return { kind: "widget", widget: part.widget };
  if (part.kind === "a2ui") return { kind: "a2ui", raw: part.raw };
  return part.kind === "invalid" ? { kind: "invalid" } : null;
}
/** Recognize only dedicated, complete fenced blocks, not inline snippets or
 * ordinary code fences. Pending blocks never create interactive controls.
 */
export function visualParts(source: string, streaming: boolean): ChatPart[] {
  const parts: ChatPart[] = [];
  let prose: string[] = [];
  let fence: { char: string; size: number; widget: "goblin-ui" | "a2ui" | null; lines: string[] } | undefined;
  let count = 0;
  const flush = () => {
    if (prose.length) parts.push({ kind: "markdown", text: prose.join("\n") });
    prose = [];
  };
  for (const line of source.split("\n")) {
    if (!fence) {
      const m = /^( {0,3})(\x60{3,}|~{3,})(.*)$/.exec(line);
      if (!m) { prose.push(line); continue; }
      const label = m[3].trim();
      const widget = m[2][0] === "\x60" && (label === "goblin-ui" || label === "a2ui") ? label : null;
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
          if (fence.widget === "a2ui") {
            if (new TextEncoder().encode(raw).length > MAX_WIDGET_BYTES) throw Error("A2UI size limit");
            parts.push({ kind: "a2ui", raw });
          } else {
            parts.push({ kind: "widget", raw, widget: parseWidget(raw) });
          }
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
  return prompt + "\n\nPresent the answer with explanatory Markdown and optionally up to 8 fenced goblin-ui JSON blocks. Each block is one version:1 object with kind and title. Allowed forms: metrics items[{label,value,note?}] (strings); bar or line with unit and items[{label,value}] (numeric values); diagram with nodes[{id,label,x,y}] and edges[{from,to}]; drawing with strokes[{tone,points:[{x,y}]}] (coordinates 0-100; tone accent, muted or warning); checklist items[{label,done}] (boolean); choice options[string]; table columns[string] and rows[string[]]; diff path and lines[{tone:context|add|remove,text}]; image path (project-relative PNG/JPEG) and exact SHA-256 sha256. Image evidence is only loaded in a scoped decision card. Use real data or label illustrative data clearly. No HTML, URLs, scripts, or tool actions in widgets. Choices only prepare an editable user reply. Keep each block under 24 KiB. For compatible external surfaces you may alternatively use an a2ui JSONL fence with A2UI v0.9.1, the basic catalog, createSurface, updateComponents with a root component, and updateDataModel. Use built-in layout and text components. For a Goblins quest surface, use catalogId https://codegoblins.local/a2ui/quest/v0_9_1 and a QuestPanel component {id,component:QuestPanel,title,child} with a short literal title and a child component ID; the catalog also supports the bounded basic components. This is presentation only, not runtime state or approval. A2UI surfaces must not request external resources or actions.";
}


/** A target is stable within an immutable question. Never address live DOM IDs. */
export interface AnnotationTarget {
  target: string;
  label: string;
}
export function annotationTargets(part: ChatPart, index: number): AnnotationTarget[] {
  const base = "part:" + index;
  if (part.kind === "markdown") return [{target: base, label: "Text / code block " + (index + 1)}];
  if (part.kind === "a2ui") return [{ target: base, label: "A2UI surface " + (index + 1) }];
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
    case "table":
      widget.rows.forEach((row, r) => row.forEach((_, c) => add("cell:" + r + ":" + c, "Row " + (r + 1) + " / " + widget.columns[c])));
      break;
    case "diff":
      widget.lines.forEach((_, i) => add("line:" + i, widget.path + " / Display line " + (i + 1)));
      break;
    case "image":
      break;
    case "choice":
      widget.options.forEach((option, i) => add("option:" + i, option));
      break;
  }
  return targets;
}
