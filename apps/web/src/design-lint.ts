import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";

export type Violation = { file: string; line: number; rule: string; message: string };

// The portrait frame and the radio dot are the only circles in DESIGN.md.
const ROUNDED_FULL_ALLOWED_FILES: readonly string[] = ["radio-option.tsx", "ui/goblin.tsx"];
const MIN_FONT_SIZE = 12;
const MIN_PIXEL_FONT_SIZE = 18;

const SEPARATOR_PATTERN = /[·•∙⋅]|&middot;|&bull;|&#183;|&#8226;/;
const HEX_COLOR_PATTERN = /#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{3,4})(?![0-9a-zA-Z_-])/;
const ARBITRARY_VALUE_PATTERN = /[a-z0-9%)]-\[|[\s"'`]\[&/;
const FONT_SIZE_DECLARATION = /font-?[sS]ize"?\s*[:=]\s*["'`]?(\d+(?:\.\d+)?)/;
const ARBITRARY_TEXT_SIZE = /text-\[(\d+(?:\.\d+)?)px\]/;
const STRING_LITERAL = /"([^"\n]*)"|'([^'\n]*)'|`([^`]*)`/g;
const SMALL_TEXT_CLASS = /(?:^|\s)text-(?:xs|sm|md)(?=\s|$)/;
const PIXEL_FONT_CLASS = /(?:^|\s)font-display(?=\s|$)/;
const JSX_TEXT = />([^<>{}]+)</g;
const COPY_SENTENCE = /(?:^|\s)[A-Z][\w'’]*(?:\s+[\w'’,-]+){3,}\.(?=\s|$)/;
const ERROR_MESSAGE = /\bError\(/;
const FIXTURE_DIRECTORY = "src/gallery/";
const TEACHING_CONTENT_FILE = "src/ui/help/help-content.ts";

function copyTexts(line: string): string[] {
  const literals = [...line.matchAll(STRING_LITERAL)].map((match) => match[1] ?? match[2] ?? match[3] ?? "");
  const jsxTexts = [...line.matchAll(JSX_TEXT)].map((match) => match[1]);
  return [...literals, ...jsxTexts];
}

type LineRule = { rule: string; message: string; test: (line: string, file: string) => boolean };

const LINE_RULES: readonly LineRule[] = [
  { rule: "no-details", message: "No <details>: a foldable row is clickable as a whole", test: (line) => /<details[\s>]/i.test(line) },
  {
    rule: "no-pill",
    message: "No pill shapes: rounded-full is for the radio dot only",
    test: (line, file) => /(?:^|[\s"'`:])rounded-full(?=[\s"'`]|$)/.test(line) && !ROUNDED_FULL_ALLOWED_FILES.some((allowed) => file.endsWith(allowed)),
  },
  { rule: "no-separator", message: "No dot or bullet separators between metadata", test: (line) => SEPARATOR_PATTERN.test(line) },
  { rule: "no-hex-color", message: "Colors come only from tokens", test: (line) => HEX_COLOR_PATTERN.test(line) },
  { rule: "no-arbitrary-value", message: "No Tailwind arbitrary values: add a token instead", test: (line) => ARBITRARY_VALUE_PATTERN.test(line) },
  { rule: "no-em-dash", message: "No em dash: use a plain hyphen", test: (line) => line.includes("\u2014") },
  {
    rule: "min-font-size",
    message: `No text smaller than ${MIN_FONT_SIZE}px`,
    test: (line) => {
      const declared = FONT_SIZE_DECLARATION.exec(line);
      const arbitrary = ARBITRARY_TEXT_SIZE.exec(line);
      return [declared, arbitrary].some((match) => match !== null && Number(match[1]) < MIN_FONT_SIZE);
    },
  },
  {
    rule: "no-helper-sentence",
    message: `No helper text and no disclaimers: copy is a label or one line of state, and sentences that teach live only in ${TEACHING_CONTENT_FILE}`,
    test: (line, file) =>
      file !== TEACHING_CONTENT_FILE && !file.startsWith(FIXTURE_DIRECTORY) && !ERROR_MESSAGE.test(line) && copyTexts(line).some((text) => COPY_SENTENCE.test(text.trim())),
  },
  {
    rule: "pixel-font-size",
    message: `Pixelify Sans is used at ${MIN_PIXEL_FONT_SIZE}px and above only`,
    test: (line) =>
      [...line.matchAll(STRING_LITERAL)].some((match) => {
        const text = match[1] ?? match[2] ?? match[3] ?? "";
        return PIXEL_FONT_CLASS.test(text) && SMALL_TEXT_CLASS.test(text);
      }),
  },
];

export function lintSource(file: string, source: string): Violation[] {
  const violations: Violation[] = [];
  source.split("\n").forEach((line, index) => {
    for (const { rule, message, test } of LINE_RULES) {
      if (test(line, file)) violations.push({ file, line: index + 1, rule, message });
    }
  });
  return violations;
}

function sourceFiles(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return sourceFiles(path);
    return /\.(?:tsx?|css)$/.test(entry.name) && !/\.test\.tsx?$/.test(entry.name) ? [path] : [];
  });
}

export function lintDirectories(root: string, directories: readonly string[]): Violation[] {
  return directories
    .flatMap((directory) => sourceFiles(join(root, directory)))
    .flatMap((path) => lintSource(relative(root, path).split(sep).join("/"), readFileSync(path, "utf8")));
}
