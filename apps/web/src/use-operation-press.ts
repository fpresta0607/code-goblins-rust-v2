import { useState, useSyncExternalStore } from "react";
import { createOperationPress } from "./operation-press";

export function useOperationPress<Scope extends string>() {
  const [operations] = useState(() => createOperationPress<Scope>(() => crypto.randomUUID()));
  const { busy, failure } = useSyncExternalStore(operations.subscribe, operations.read);
  return { busy, failure, press: operations.press };
}
