import { createOperationIntents } from "./operation-intents.ts";
import { failureMessage } from "./ui/loadable.ts";

export type PressIntent<Scope extends string> = { key: string; scope: Scope };
export type PressFailure<Scope extends string> = { scope: Scope; message: string };
export type PressState<Scope extends string> = { busy: PressIntent<Scope> | null; failure: PressFailure<Scope> | null };

export function createOperationPress<Scope extends string>(createId: () => string) {
  const intents = createOperationIntents(createId);
  const listeners = new Set<() => void>();
  let state: PressState<Scope> = { busy: null, failure: null };
  const publish = (next: PressState<Scope>) => {
    state = next;
    for (const listener of listeners) listener();
  };

  const press = async (intent: PressIntent<Scope>, send: (operationId: string) => Promise<unknown>): Promise<boolean> => {
    if (state.busy) return false;
    const operationId = intents.operation(intent.key, {});
    publish({ busy: intent, failure: null });
    try {
      await send(operationId);
    } catch (error) {
      publish({ busy: null, failure: { scope: intent.scope, message: failureMessage(error) } });
      return false;
    }
    intents.complete(intent.key);
    publish({ busy: null, failure: null });
    return true;
  };

  return {
    press,
    read: () => state,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export type OperationPress<Scope extends string> = ReturnType<typeof createOperationPress<Scope>>;
