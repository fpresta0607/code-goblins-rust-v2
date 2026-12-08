/** One operation ID per scope and payload: retrying the same request after an
 * unclear failure reuses its ID, so the controller can refuse a repeat. */
export function createOperationIntents(createId: () => string) {
  const intents = new Map<string, { payload: string; id: string }>();
  return {
    operation(scope: string, payload: unknown): string {
      const text = JSON.stringify(payload);
      const existing = intents.get(scope);
      if (existing?.payload === text) return existing.id;
      const id = createId();
      intents.set(scope, { payload: text, id });
      return id;
    },
    complete(scope: string): void {
      intents.delete(scope);
    },
  };
}

export type OperationIntents = ReturnType<typeof createOperationIntents>;
