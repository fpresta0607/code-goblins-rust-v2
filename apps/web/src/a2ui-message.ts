import { MessageProcessor, STRICT_VALIDATION, type Catalog } from "@a2ui/web_core";
import type { ReactCatalogComponent } from "@a2ui/react";
import { basicCatalog } from "@a2ui/web_core/v0_9/basic_catalog";

const CATALOG_091 = "https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json";
// A catalog identifier is an inert identifier, never a URL to fetch.
export const QUEST_CATALOG = "https://codegoblins.local/a2ui/quest/v0_9_1";
// Retain the concrete React catalog type rather than erasing it via ConstructorParameters.
type CatalogList = Catalog<ReactCatalogComponent>[];
const MAX_BYTES = 24 * 1024;
const MAX_MESSAGES = 48;
const MAX_SURFACES = 4;
const MAX_COMPONENTS = 96;
const MAX_DEPTH = 12;
const passive = new Set(["Text", "Icon", "Row", "Column", "List", "Card", "Tabs", "Divider"]);
const localInputs = new Set(["TextField", "CheckBox", "ChoicePicker", "Slider", "DateTimeInput"]);
const lifecycle = new Set(["createSurface", "updateComponents", "updateDataModel", "deleteSurface"]);
const blocked = new Set([
  "__proto__", "constructor", "prototype", "call", "@call", "@agentCall",
  "action", "actions", "url", "src", "media", "sendDataModel", "theme",
]);

function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw Error("Expected an A2UI object");
  return value as Record<string, unknown>;
}

function checkLocalValue(value: unknown, depth = 0): void {
  if (depth > MAX_DEPTH) throw Error("A2UI nesting exceeds the limit");
  if (value === null || typeof value === "boolean" || typeof value === "number") return;
  if (typeof value === "string") {
    if (value.length > 8192 || value.includes("\0")) throw Error("Invalid A2UI value");
    return;
  }
  if (Array.isArray(value)) {
    if (value.length > MAX_COMPONENTS) throw Error("A2UI collection exceeds the limit");
    for (const item of value) checkLocalValue(item, depth + 1);
    return;
  }
  for (const [key, item] of Object.entries(object(value))) {
    if (blocked.has(key)) throw Error("A2UI surface requested an unavailable capability");
    if (key === "path") {
      if (typeof item !== "string" || !item.startsWith("/") ||
          item.split("/").some(segment => blocked.has(segment.replaceAll("~1", "/").replaceAll("~0", "~")))) {
        throw Error("Invalid A2UI data binding");
      }
    }
    checkLocalValue(item, depth + 1);
  }
}

export function drawnSurfaces(processor: MessageProcessor<ReactCatalogComponent>) {
  return Array.from(processor.model.surfacesMap.values()).filter((surface) => surface.componentsModel.has(surface.rootId));
}

export function loadA2ui(raw: string, readOnly: boolean, catalogs: CatalogList = [basicCatalog]) {
  if (new TextEncoder().encode(raw).length > MAX_BYTES) throw Error("A2UI surface exceeds the limit");
  const lines = raw.split("\n").filter(line => line.trim());
  if (!lines.length || lines.length > MAX_MESSAGES) throw Error("Invalid A2UI stream length");

  const surfaces = new Set<string>();
  const active = new Set<string>();
  const components = new Map<string, Set<string>>();
  const questSurfaces = new Set<string>();
  const hasQuestCatalog = catalogs.some(catalog => catalog.id === QUEST_CATALOG);
  const messages = lines.map(line => {
    const item = object(JSON.parse(line));
    const { version, ...operations } = item;
    const keys = Object.keys(operations);
    if ((version !== "v0.9" && version !== "v0.9.1") || keys.length !== 1 || !lifecycle.has(keys[0])) {
      throw Error("Unsupported A2UI message");
    }
    const operation = keys[0];
    const payload = object(operations[operation]);
    checkLocalValue(payload);
    const id = payload.surfaceId;
    if (typeof id !== "string" || blocked.has(id) || !/^[a-zA-Z0-9_-]{1,64}$/.test(id)) throw Error("Invalid A2UI surface ID");
    if (operation === "createSurface") {
      const quest = payload.catalogId === QUEST_CATALOG && hasQuestCatalog;
      if (surfaces.has(id) || surfaces.size >= MAX_SURFACES ||
          (!quest && payload.catalogId !== basicCatalog.id && payload.catalogId !== CATALOG_091)) {
        throw Error("Unsupported A2UI catalog or surface");
      }
      if (Object.keys(payload).some(key => !["surfaceId", "catalogId"].includes(key))) {
        throw Error("Unexpected A2UI surface attributes");
      }
      surfaces.add(id);
      active.add(id);
      components.set(id, new Set());
      if (quest) questSurfaces.add(id);
      else payload.catalogId = basicCatalog.id;
    } else if (!active.has(id)) {
      throw Error("Unknown A2UI surface");
    } else if (operation === "updateComponents") {
      if (!Array.isArray(payload.components)) throw Error("Missing A2UI components");
      const known = components.get(id)!;
      for (const value of payload.components) {
        const node = object(value);
        const kind = node.component;
        const questPanel = kind === "QuestPanel" && questSurfaces.has(id);
        if (typeof node.id !== "string" || blocked.has(node.id) || !/^[a-zA-Z0-9_-]{1,64}$/.test(node.id) ||
            typeof kind !== "string" || (!questPanel && !passive.has(kind) && (readOnly || !localInputs.has(kind)))) {
          throw Error("Unsupported A2UI component");
        }
        if (questPanel && (Object.keys(node).some(key => !["id", "component", "title", "child"].includes(key)) ||
            typeof node.title !== "string" || !node.title.trim() || node.title.length > 120 ||
            typeof node.child !== "string" || blocked.has(node.child) || !/^[a-zA-Z0-9_-]{1,64}$/.test(node.child))) {
          throw Error("Invalid Goblins quest panel");
        }
        known.add(node.id);
        if (known.size > MAX_COMPONENTS) throw Error("A2UI component limit reached");
      }
    } else if (operation === "deleteSurface") {
      active.delete(id);
    }
    return { version, [operation]: payload };
  });
  const processor = new MessageProcessor<ReactCatalogComponent>(catalogs, undefined, { validationConfig: STRICT_VALIDATION });
  try {
    if (processor.processMessagesWithErrors(messages).length) throw Error("Invalid A2UI component graph or data");
    return processor;
  } catch (error) {
    processor.dispose();
    throw error;
  }
}
