import { useState } from "react";
import { Icon } from "../Icon";
import { FlowDiagram } from "../ui/cards/flow-diagram";
import { MarkedPicture } from "../ui/cards/marked-picture";
import { PlanMark } from "../ui/cards/plan-mark";
import { PlanReview, type PlanNote } from "../ui/cards/plan-review";
import { Tile } from "../ui/tile";
import { AppWindow } from "./app-window";
import { PLAN_LINKS, PLAN_NODES, PLAN_NOTES } from "./card-fixtures";
import { CommandCenterKeycap } from "./command-center-keycap";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import { PageSample } from "./page-sample";
import { WorkChat } from "./work-chat";

export function PlanReviewScene() {
  const [notes, setNotes] = useState<readonly PlanNote[]>(PLAN_NOTES);
  const [draft, setDraft] = useState("");
  const [declineNote, setDeclineNote] = useState<string | null>(null);
  const addNote = () => {
    setNotes((current) => [...current, { target: "Whole plan", text: draft.trim() }]);
    setDraft("");
  };
  return (
    <AppWindow title="Review a plan" isCollapsed>
      <CrewSidebar isCollapsed openIds={["ceo"]} commandCenterCount={1} />
      <div className="grid grid-work-tiled min-h-0 min-w-0">
        <WorkChat
          prompt="Plan the checkout retry before anyone builds it."
          reply="Sage wrote the plan. It changes how failed charges are handled, so I want your eyes on it first."
        >
          <CommandCenterKeycap />
        </WorkChat>
        <div className="grid min-h-0 min-w-0 border-l border-divider bg-divider">
          <Tile lead={<Icon name="inbox" />} name="Command Center" detail="plan review" onNewTile={noop} onClose={noop}>
            <PlanReview
              persona="planner"
              asker="Sage asks you to review this plan"
              title="Checkout retry"
              document={
                <>
                  <p>
                    Retry a failed charge <PlanMark text="up to three times" pin={1} /> with a growing delay, then hand the order to support.
                  </p>
                  <FlowDiagram label="Cart to Charge to Receipt, with a Retry queue under Charge" nodes={PLAN_NODES} links={PLAN_LINKS} />
                  <p>The retry queue is a new table. Orders in it show a banner on the receipt page.</p>
                  <MarkedPicture pin={3}>
                    <PageSample />
                  </MarkedPicture>
                </>
              }
              notes={notes}
              draft={draft}
              decline={{ note: declineNote, onNoteChange: setDeclineNote, onConfirm: noop }}
              onDraftChange={setDraft}
              onAddNote={addNote}
              onDictate={noop}
              onApprove={noop}
              onSendNotes={noop}
            />
          </Tile>
        </div>
      </div>
    </AppWindow>
  );
}
