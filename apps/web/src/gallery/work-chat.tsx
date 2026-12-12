import type { ReactNode } from "react";
import { Stream } from "../ui/stream/stream";
import { UserMessage } from "../ui/stream/user-message";
import { Wall } from "../ui/wall";
import { ComposerFixture } from "./composer-fixture";

type WorkChatProps = { prompt: string; reply: string; children?: ReactNode };

export function WorkChat({ prompt, reply, children }: WorkChatProps) {
  return (
    <div className="relative isolate grid grid-chat min-h-0 min-w-0">
      <Wall scene="working" isVeiled />
      <Stream>
        <UserMessage>{prompt}</UserMessage>
        <p className="max-w-measure">{reply}</p>
        {children}
      </Stream>
      <div className="px-6 pb-6">
        <ComposerFixture variant="dock" initialMode="ask" placeholder="Tell the CEO" />
      </div>
    </div>
  );
}
