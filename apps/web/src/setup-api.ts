import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { ApiError, createRequester } from "./client.ts";

const id = z.string().min(1);

const dependencySchema = z.object({
  id,
  name: z.string().min(1),
  found: z.boolean(),
  version: z.string().min(1).nullable(),
  detail: z.string().nullable(),
  is_current: z.boolean().nullable().default(null),
  installed: z.string().min(1).nullable().default(null),
});
export type SetupDependency = z.infer<typeof dependencySchema>;

const stepSchema = z.object({
  id,
  title: z.string().min(1),
  prepares: boundedArray(id, 64),
  needs_administrator: z.boolean(),
  by_hand: z.string().min(1).nullable(),
});
export type SetupStep = z.infer<typeof stepSchema>;

export const setupReportSchema = z.object({
  dependencies: boundedArray(dependencySchema, 64),
  preparation: boundedArray(stepSchema, 64),
});
export type SetupReport = z.infer<typeof setupReportSchema>;

const preparedSchema = z.discriminatedUnion("outcome", [
  z.object({ outcome: z.literal("installed") }),
  z.object({ outcome: z.literal("refused"), reason: z.string().min(1) }),
  z.object({ outcome: z.literal("failed"), reason: z.string().min(1) }),
]);
export type SetupPrepared = z.infer<typeof preparedSchema>;

export const INSTALL_STEP = "install";
export const PARTS_STEP = "parts";

const partsAnswerSchema = setupReportSchema.extend({ prepared: preparedSchema });
export type SetupPartsAnswer = { prepared: SetupPrepared; report: SetupReport };

function checked<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error("The controller returned a setup this screen does not understand.");
  return result.data;
}

const REFUSED_TO_THIS_DEVICE = 403;

export function createSetupClient(token: string) {
  const request = createRequester(token);
  const status = async (signal?: AbortSignal) => checked(setupReportSchema, await request("/setup", undefined, signal));
  return {
    status,
    statusHere: async (signal?: AbortSignal): Promise<SetupReport | null> => {
      try {
        return await status(signal);
      } catch (error) {
        if (error instanceof ApiError && error.status === REFUSED_TO_THIS_DEVICE) return null;
        throw error;
      }
    },
    install: async () => checked(z.object({ prepared: preparedSchema }), await request("/setup/prepare", { step: INSTALL_STEP })).prepared,
    installParts: async (operationId: string): Promise<SetupPartsAnswer> => {
      const { prepared, dependencies, preparation } = checked(partsAnswerSchema, await request("/setup/parts", { operation_id: operationId }));
      return { prepared, report: { dependencies, preparation } };
    },
  };
}
export type SetupClient = ReturnType<typeof createSetupClient>;
