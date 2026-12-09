import { useState } from "react";
import type { UpdatesReport } from "../settings-api";
import { UpdatesSection } from "../ui/settings/updates-section";
import { noop } from "./fixtures";
import { FIXTURE_NOW } from "./settings-fixtures";

export function UpdatesFixture({ report, isAutomatic }: { report: UpdatesReport; isAutomatic: boolean }) {
  const [isAutoUpdate, setIsAutoUpdate] = useState(isAutomatic);
  return (
    <UpdatesSection
      updates={{ status: "ready", data: report }}
      isAutoUpdate={{ status: "ready", data: isAutoUpdate }}
      now={FIXTURE_NOW}
      onApply={noop}
      onApplyAll={noop}
      onSetAutoUpdate={setIsAutoUpdate}
      onRetry={noop}
    />
  );
}
