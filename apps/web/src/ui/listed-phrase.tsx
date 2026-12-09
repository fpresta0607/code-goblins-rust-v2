import { NameText } from "./name-text";
import type { Name, Phrase } from "./phrase";
import { PhraseText } from "./phrase-text";

export function ListedPhrase({ phrase, list }: { phrase: Phrase; list: readonly Name[] }) {
  return (
    <span className="grid min-w-0 gap-1">
      <span className="wrap-anywhere">
        <PhraseText phrase={phrase} />
      </span>
      {list.length > 0 && (
        <ul className="grid gap-1">
          {list.map((name, index) => (
            <li key={index}>
              <NameText name={name} />
            </li>
          ))}
        </ul>
      )}
    </span>
  );
}
