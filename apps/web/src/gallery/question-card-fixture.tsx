import { useState } from "react";
import { QuestionCard } from "../ui/cards/question-card";
import { QUESTION_NOTES, QUESTION_OPTIONS } from "./card-fixtures";
import { noop } from "./fixtures";

export function QuestionCardFixture({ initialSelectedId = "fix" }: { initialSelectedId?: string | null }) {
  const [selectedId, setSelectedId] = useState<string | null>(initialSelectedId);
  const [otherText, setOtherText] = useState("");
  const [position, setPosition] = useState(0);
  return (
    <QuestionCard
      persona="ceo"
      asker="The CEO asks"
      age="4m"
      question="Fix the checkout race now, or quarantine the test and ship?"
      notes={QUESTION_NOTES}
      options={QUESTION_OPTIONS}
      selectedId={selectedId}
      otherText={otherText}
      position={position}
      total={4}
      onSelect={setSelectedId}
      onOtherTextChange={setOtherText}
      onPositionChange={setPosition}
      onDismiss={noop}
      onSend={noop}
    />
  );
}
