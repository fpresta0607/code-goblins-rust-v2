import { useState } from "react";
import type { DiffRow } from "../line-diff";
import { ActionRow } from "../ui/stream/action-row";
import { ConnectorRow } from "../ui/stream/connector-row";
import { DiffBlock, DIFF_PREVIEW_ROWS } from "../ui/stream/diff-block";
import { DiffCounts } from "../ui/stream/diff-counts";
import { FoldLine } from "../ui/stream/fold-line";
import { HelperRow } from "../ui/stream/helper-row";
import { PlanCard } from "../ui/stream/plan-card";
import { ShellBlock } from "../ui/stream/shell-block";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";

const EDIT_ROWS: readonly DiffRow[] = [
  { tone: "skip", count: 41 },
  { tone: "context", text: "fn renew(session: &mut Session) {" },
  { tone: "remove", text: "    session.expire();" },
  { tone: "add", text: "    session.refresh();" },
  { tone: "add", text: "    session.expire_after(REFRESH_WINDOW);" },
  { tone: "context", text: "}" },
  { tone: "skip", count: 12 },
];

const LONG_ROWS: readonly DiffRow[] = Array.from({ length: DIFF_PREVIEW_ROWS + 18 }, (_, index) => ({ tone: "add", text: `const CASE_${index + 1}: u32 = ${index + 1};` }));

/** What stream rows open to, and the states they take when a goblin reports less. */
export function StreamDetailSection() {
  const [isEditOpen, setIsEditOpen] = useState(true);
  const [isCallOpen, setIsCallOpen] = useState(true);
  const [isThoughtOpen, setIsThoughtOpen] = useState(true);
  return (
    <GallerySection id="stream-detail" title="Stream detail">
      <GalleryGroup title="An edit open to its diff, and a long diff showing its first rows">
        <div className="grid max-w-composer grid-cols-1 gap-3">
          <ActionRow icon="edit" verb="Edit" target="src/auth/session.rs" note={<DiffCounts added={2} removed={1} />} isOpen={isEditOpen} onToggle={() => setIsEditOpen((current) => !current)}>
            <DiffBlock path="src/auth/session.rs" rows={EDIT_ROWS} />
          </ActionRow>
          <DiffBlock path="tests/cases.rs" rows={LONG_ROWS} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="A connector call open to what it returned, and output no command line produced">
        <div className="grid max-w-composer grid-cols-1 gap-3">
          <ConnectorRow provider="github" name="GitHub" tool="Search issues" duration="0.8s" isOpen={isCallOpen} onOpen={() => setIsCallOpen((current) => !current)}>
            <ShellBlock lines={[{ text: "Login fails after the session expires" }, { text: "Refresh runs twice on resume" }]} />
          </ConnectorRow>
          <ShellBlock lines={[{ text: "14 passed, 0 failed" }]} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Thinking, folded and open">
        <div className="grid max-w-composer grid-cols-1 gap-1">
          <FoldLine icon="spark" label="Thought 2.4s" isOpen={false} onClick={() => undefined} />
          <FoldLine icon="spark" label="Thought 6.0s" isOpen={isThoughtOpen} onClick={() => setIsThoughtOpen((current) => !current)} />
          {isThoughtOpen && <p className="ml-6 max-w-measure text-sm text-muted">The timer starts after the token has expired, so the refresh always loses the race.</p>}
        </div>
      </GalleryGroup>

      <GalleryGroup title="A helper with no session to open, and a plan step its goblin marked">
        <div className="grid max-w-composer grid-cols-1 gap-3">
          <HelperRow persona="general" state="working" name="Scout" task="Find tests that assume the old order" />
          <PlanCard
            title="Plan"
            steps={[
              { label: "Reproduce the failure", status: "done", priority: "high" },
              { label: "Move the refresh ahead of expiry", status: "current", priority: "high" },
              { label: "Tidy the test names", status: "pending", priority: "low" },
            ]}
          />
        </div>
      </GalleryGroup>
    </GallerySection>
  );
}
