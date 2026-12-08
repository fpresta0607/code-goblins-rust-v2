import { isFeatureId, THEMES, WIDTHS, type FeatureId, type Width } from "./feature-map.ts";
import type { Theme } from "./theme";

export type FeatureCommand =
  | { kind: "list" }
  | { kind: "drive"; id: FeatureId; theme: Theme; width: Width; out: string | null }
  | { kind: "error"; message: string };

const refuse = (message: string): FeatureCommand => ({ kind: "error", message });
const isTheme = (value: string): value is Theme => THEMES.some((theme) => theme === value);
const isWidth = (value: string): value is Width => WIDTHS.some((width) => width === value);

export function parseFeatureArguments(argv: readonly string[]): FeatureCommand {
  if (argv.length === 0) return { kind: "list" };
  let id: FeatureId | null = null;
  let theme: Theme = "night";
  let width: Width = "desktop";
  let out: string | null = null;
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (!argument.startsWith("--")) {
      if (!isFeatureId(argument)) return refuse(`Unknown feature: ${argument}`);
      if (id !== null) return refuse(`Name one feature, not ${id} and ${argument}`);
      id = argument;
      continue;
    }
    if (argument !== "--theme" && argument !== "--width" && argument !== "--out") return refuse(`Unknown option: ${argument}`);
    const value = argv[index + 1];
    if (value === undefined) return refuse(`${argument} needs a value`);
    index += 1;
    if (argument === "--theme") {
      if (!isTheme(value)) return refuse(`--theme is ${THEMES.join(" or ")}, not ${value}`);
      theme = value;
    } else if (argument === "--width") {
      if (!isWidth(value)) return refuse(`--width is ${WIDTHS.join(" or ")}, not ${value}`);
      width = value;
    } else {
      out = value;
    }
  }
  if (id === null) return refuse("Name a feature to drive");
  return { kind: "drive", id, theme, width, out };
}
