import { useState } from "react";
import { StorageSection } from "../ui/settings/storage-section";
import { noop } from "./fixtures";
import { STORAGE } from "./settings-fixtures";

export function StorageFixture() {
  const [limit, setLimit] = useState(STORAGE.regenerable_limit_bytes);
  return <StorageSection storage={{ status: "ready", data: { ...STORAGE, regenerable_limit_bytes: limit } }} onSetLimit={setLimit} onClear={noop} onRetry={noop} />;
}
