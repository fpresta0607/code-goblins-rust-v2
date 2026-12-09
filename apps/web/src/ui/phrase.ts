export type Name = { name: string; tell?: string };
export type Phrase = readonly (string | Name)[];

const LIST = new Intl.ListFormat("en", { style: "long", type: "conjunction" });

export function namesPhrase(names: readonly Name[]): Phrase {
  let next = 0;
  return LIST.formatToParts(names.map((name) => name.name)).map((part) => {
    if (part.type === "literal") return part.value;
    next += 1;
    return names[next - 1];
  });
}
