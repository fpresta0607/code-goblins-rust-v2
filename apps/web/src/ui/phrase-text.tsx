import { Fragment } from "react";
import { NameText } from "./name-text";
import type { Phrase } from "./phrase";

export function PhraseText({ phrase }: { phrase: Phrase }) {
  return (
    <>
      {phrase.map((part, index) => (
        <Fragment key={index}>{typeof part === "string" ? part : <NameText name={part} />}</Fragment>
      ))}
    </>
  );
}
