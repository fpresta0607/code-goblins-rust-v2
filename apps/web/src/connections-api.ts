import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { boundedRecord } from "./bounded-record.ts";
import { createRequester } from "./client.ts";
import { connectorSchema } from "./settings-api.ts";

const id = z.string().min(1);

const connectorDetailSchema = connectorSchema.extend({
  transport: z.object({ kind: z.enum(["stdio", "http"]) }),
  approval_required: z.boolean().default(true),
  auth_profile_id: id.nullish(),
});
export type ConnectorDetail = z.infer<typeof connectorDetailSchema>;

const signInSchema = z.object({
  id,
  label: z.string().min(1),
  readiness: z.enum(["unchecked", "declared_ready", "needs_login"]).default("unchecked"),
});
export type ConnectorSignIn = z.infer<typeof signInSchema>;

const catalogSchema = z.object({
  document: z.object({ mcp_servers: boundedArray(connectorDetailSchema, 512), auth_profiles: boundedArray(signInSchema, 512) }),
});

const importRoots = boundedArray(id, 1, 1);
const reviewSchema = z.object({
  revision: z.number().int().positive(),
  project_id: id,
  connector: z.object({
    version: id,
    server: z.object({
      id,
      label: id,
      enabled: z.literal(true),
      is_registry_import: z.literal(true),
      approval_required: z.literal(true),
      project_roots: importRoots,
      allowed_tools: boundedArray(id, 256),
      environment_id: id.nullable(),
      auth_profile_id: z.null(),
      transport: z.discriminatedUnion("kind", [
        z.object({ kind: z.literal("http"), url: id }),
        z.object({ kind: z.literal("stdio"), executable: id, arguments: boundedArray(z.object({ kind: z.literal("literal"), value: id }), 256) }),
      ]),
    }),
    environment: z.object({
      project_roots: importRoots.optional(),
      inherit: boundedArray(id, 2).optional(),
      unset: boundedArray(id, 0).optional(),
      set: boundedRecord(z.object({ kind: z.literal("secret"), reference: z.object({ kind: z.literal("environment"), name: id }) }), 254),
    }).passthrough().nullable(),
  }),
});
export type ConnectorReview = z.infer<typeof reviewSchema>;
type ImportRequest = { project_id: string; manifest: string; allowed_tools: string[] };

const callSchema = z.object({
  operation_id: id,
  project_id: id,
  server_id: id,
  tool: z.string().min(1),
  state: z.enum(["awaiting_approval", "pending", "complete", "uncertain", "denied"]),
  created_at_ms: z.number().int().nonnegative(),
});
export type ConnectorCall = z.infer<typeof callSchema>;

function checked<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error("The controller returned connectors this screen does not understand.");
  return result.data;
}

export function createConnectionsClient(token: string) {
  const request = createRequester(token);
  return {
    review: async (body: ImportRequest) =>
      checked(z.object({ review: reviewSchema }), await request("/mcp/import", body)).review,
    confirm: async (body: ImportRequest, confirm: ConnectorReview) =>
      checked(z.object({ saved: z.literal(true) }), await request("/mcp/import", { ...body, confirm })),
    catalog: async (signal?: AbortSignal) => {
      const { document } = checked(catalogSchema, await request("/catalog", undefined, signal));
      return { connectors: document.mcp_servers, signIns: document.auth_profiles };
    },
    calls: async (projectId: string, signal?: AbortSignal) =>
      checked(z.object({ operations: boundedArray(callSchema, 200) }), await request(`/mcp/operations?project_id=${encodeURIComponent(projectId)}`, undefined, signal)).operations,
  };
}
export type ConnectionsClient = ReturnType<typeof createConnectionsClient>;
