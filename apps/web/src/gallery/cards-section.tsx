import { ReviewCard } from "../ui/cards/review-card";
import { diffRows } from "../line-diff";
import { PermissionCard } from "../ui/cards/permission-card";
import { RunCard } from "../ui/cards/run-card";
import { DiffBlock } from "../ui/stream/diff-block";
import { BarList } from "../ui/stream/bar-list";
import { AwayReportFixture } from "./away-report-fixture";
import { AWAY_NEEDS, AWAY_PROBLEMS, CHANGE_FACTS, OUTSIDE_FACTS, PERMISSION_FACTS, REVIEW_FACTS, RUN_FACTS } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import { ModelChangeStates } from "./model-change-states";
import { PageSample } from "./page-sample";
import { QuestionCardFixture } from "./question-card-fixture";
import { SetupAgentsFixture } from "./setup-agents-fixture";
import { SetupCeoFixture } from "./setup-ceo-fixture";
import { SetupProjectsFixture } from "./setup-projects-fixture";
import { SetupStates } from "./setup-states";
import { SignInStates } from "./sign-in-states";
import { StepCardFixture } from "./step-card-fixture";

export function CardsSection() {
  return (
    <GallerySection id="cards" title="Cards">
      <GalleryGroup title="Question, command and sign-in step">
        <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2 rounded-surface p-2 ring-1 ring-divider sm:p-6">
          <QuestionCardFixture />
          <div className="grid gap-6">
            <RunCard persona="operations" asker="Rook asks you to run this" command="npm run migrate -- --env staging" facts={RUN_FACTS} onCopy={noop} onSkip={noop} onRun={noop} />
            <StepCardFixture kind="sign-in" />
            <StepCardFixture kind="key" />
          </div>
        </div>
      </GalleryGroup>

      <GalleryGroup title="Permission: a command, a file change, and a command from outside the sandbox">
        <div className="grid grid-cols-1 items-start gap-6 xl:grid-cols-3 rounded-surface p-2 ring-1 ring-divider sm:p-6">
          <PermissionCard persona="operations" asker="Rook" command="npm run migrate -- --env staging" rawInput={JSON.stringify({ command: "npm run migrate -- --env staging" })} facts={PERMISSION_FACTS} onCopy={noop} onDecline={noop} onAllowInChat={noop} onAllowOnce={noop} />
          <PermissionCard
            persona="builder"
            asker="Pip"
            command={null}
            rawInput={JSON.stringify({ path: "src/form.rs" })}
            changes={<DiffBlock path="/projects/shop-api/src/form.rs" rows={diffRows("let total = 0;\n", "let total = cart.sum();\n")} />}
            facts={CHANGE_FACTS}
            onDecline={noop}
            onAllowInChat={noop}
            onAllowOnce={noop}
          />
          <PermissionCard persona="operations" asker="Rook" command="git -C ~/notes pull" rawInput={JSON.stringify({ command: "git -C ~/notes pull" })} facts={OUTSIDE_FACTS} onCopy={noop} onDecline={noop} onAllowOnce={noop} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Question with no answer yet">
        <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2 rounded-surface p-2 ring-1 ring-divider sm:p-6">
          <QuestionCardFixture initialSelectedId={null} />
          <QuestionCardFixture initialSelectedId="other" />
        </div>
      </GalleryGroup>

      <GalleryGroup title="A lone question with its evidence, and a command in a stack">
        <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2 rounded-surface p-2 ring-1 ring-divider sm:p-6">
          <QuestionCardFixture
            total={1}
            evidence={
              <BarList
                label="Checkout test runs: 11 passed, 1 failed"
                bars={[
                  { label: "passed", value: "11", ratio: 1 },
                  { label: "failed", value: "1", ratio: 0.09, isMuted: true },
                ]}
              />
            }
          />
          <RunCard
            persona="operations"
            asker="Rook asks you to run this"
            command="npm run migrate -- --env staging"
            facts={RUN_FACTS}
            pager={{ position: 1, total: 4, onPositionChange: noop }}
            onCopy={noop}
            onSkip={noop}
            onRun={noop}
          />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Review">
        <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2 rounded-surface p-2 ring-1 ring-divider sm:p-6">
          <ReviewCard
            persona="reviewer"
            asker="Moss reviewed Login tests"
            facts={REVIEW_FACTS}
            picture={<PageSample />}
            pictureCaption="login-after.png"
            onOpenPicture={noop}
            onOpenChanges={noop}
            onSendBack={noop}
            onMerge={noop}
          />
        </div>
      </GalleryGroup>

      <GalleryGroup title="The return report panel: three things need you, one decision already changed and one change refused; and a quiet stretch after a reset">
        <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2">
          <AwayReportFixture label="Return report: needs you" needsYou={AWAY_NEEDS} failure={{ seq: 5, message: "this decision was already changed with other words" }} heldShows={6} />
          <AwayReportFixture label="Return report: nothing needs you" needsYou={[]} problems={AWAY_PROBLEMS} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Setup">
        <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2 rounded-surface p-2 ring-1 ring-divider sm:p-6">
          <div className="col-span-full">
            <SetupAgentsFixture />
          </div>
          <SetupProjectsFixture initialId="atlas" />
          <SetupCeoFixture />
        </div>
      </GalleryGroup>
      <SetupStates />
      <SignInStates />
      <ModelChangeStates />
    </GallerySection>
  );
}
