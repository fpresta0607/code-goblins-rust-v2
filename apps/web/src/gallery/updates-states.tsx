import { UpdateNotice } from "../ui/settings/update-notice";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { UPDATES_IN_FLIGHT, UPDATES_NONE, UPDATES_ONE, UPDATES_SEVERAL, UPDATES_WITH_PROGRAM } from "./settings-fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";
import { UpdatesFixture } from "./updates-fixture";

export function UpdatesStates() {
  return (
    <>
      <StateGrid title="Updates">
        <StateTile icon="settings" name="Settings" detail="nothing pending">
          <UpdatesFixture report={UPDATES_NONE} isAutomatic />
        </StateTile>
        <StateTile icon="settings" name="Settings" detail="one update">
          <UpdatesFixture report={UPDATES_ONE} isAutomatic={false} />
        </StateTile>
        <StateTile icon="settings" name="Settings" detail="several updates">
          <UpdatesFixture report={UPDATES_SEVERAL} isAutomatic={false} />
        </StateTile>
        <StateTile icon="settings" name="Settings" detail="updates in flight">
          <UpdatesFixture report={UPDATES_IN_FLIGHT} isAutomatic />
        </StateTile>
        <StateTile icon="settings" name="Settings" detail="an agent program">
          <UpdatesFixture report={UPDATES_WITH_PROGRAM} isAutomatic={false} />
        </StateTile>
      </StateGrid>
      <GalleryGroup title="Update notice">
        <div className="flex flex-wrap items-start gap-6">
          <UpdateNotice updates={UPDATES_ONE.updates} onApply={noop} onOpen={noop} onDismiss={noop} />
          <UpdateNotice updates={UPDATES_ONE.updates} isApplying onApply={noop} onOpen={noop} onDismiss={noop} />
          <UpdateNotice updates={UPDATES_SEVERAL.updates} onApply={noop} onOpen={noop} onDismiss={noop} />
        </div>
      </GalleryGroup>
    </>
  );
}
