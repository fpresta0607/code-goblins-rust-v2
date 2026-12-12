import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { ApiError, createRequester } from "./client.ts";
import { gateReceiptSchema } from "./settings-api.ts";

const id = z.string().min(1);
const commitHash = z.string().regex(/^[0-9a-f]{7,64}$/);
const sha256 = z.string().regex(/^[a-f0-9]{64}$/);
const timestamp = z.number().int().nonnegative();
const MAX_PICTURE_BYTES = 8 * 1024 * 1024;
const MAX_PICTURE_SIDE = 8192;
const MAX_PICTURE_AREA = 32_000_000;
const PICTURE_TYPES: readonly string[] = ["image/png", "image/jpeg"];
const PROJECT_PICTURE_TYPES = [...PICTURE_TYPES, "image/gif", "image/webp"];

const fileContentSchema = z.object({ path: z.string().min(1), content: z.string(), sha256 });
export type FileContent = z.infer<typeof fileContentSchema>;

const changesSchema = z.object({ head: commitHash.nullable(), branch: z.string().min(1).nullable(), summary: z.string(), diff: z.string(), truncated: z.boolean() });
export type Changes = z.infer<typeof changesSchema>;

const gateSchema = gateReceiptSchema.extend({ updated_at_ms: timestamp });
export type Gate = z.infer<typeof gateSchema>;

const commitRecordSchema = z.object({ operation_id: id, branch: z.string().min(1), state: z.string().min(1), head: commitHash.nullable(), error: z.string().nullable() });
const webAddress = z.string().url().startsWith("https://");
const shipRecordSchema = z.object({ operation_id: id, gate_id: id, head: commitHash, state: z.string().min(1), url: webAddress.nullable(), error: z.string().nullable() });
const mergeRecordSchema = z.object({ operation_id: id, gate_id: id, head: commitHash, url: webAddress, state: z.string().min(1), error: z.string().nullable() });
export type CommitRecord = z.infer<typeof commitRecordSchema>;
export type ShipRecord = z.infer<typeof shipRecordSchema>;
export type MergeRecord = z.infer<typeof mergeRecordSchema>;

const historyCommitSchema = z.object({ id: commitHash, subject: z.string(), author: z.string().min(1), chat_id: id.nullish(), committed_at_ms: timestamp });
const historySchema = z.object({ commits: boundedArray(historyCommitSchema, 200), truncated: z.boolean() });
const commitDiffSchema = z.object({ commit: historyCommitSchema, diff: z.string(), truncated: z.boolean() });
export type HistoryCommit = z.infer<typeof historyCommitSchema>;
export type History = z.infer<typeof historySchema>;
export type CommitDiff = z.infer<typeof commitDiffSchema>;

const noteSchema = z.object({ id, path: z.string().min(1), line: z.number().int().positive(), end_line: z.number().int().positive().optional(), text: z.string().min(1), head: commitHash.nullable(), created_at_ms: timestamp });
const permissionsSchema = z.object({ can_edit_files: z.boolean() });
export type Permissions = z.infer<typeof permissionsSchema>;

const errorSchema = z.object({ error: z.string().min(1) });

export type Picture = { blob: Blob; width: number; height: number; sha256: string };
export type CommitInput = { operation_id: string; branch: string; message: string; expected_fingerprint: string };
export type ShipInput = { operation_id: string; gate_id: string; title: string };
export type MergeInput = { operation_id: string; ship_operation_id: string; gate_id: string; expected_head: string };
export type SaveInput = { operation_id: string; path: string; expected_sha256: string; content: string };
export type NoteInput = { operation_id: string; path: string; line: number; end_line?: number; head: string | null; text: string };

function checked<Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, value: unknown): Output {
  const result = schema.safeParse(value);
  if (!result.success) throw new Error("The controller returned project data this screen does not understand.");
  return result.data;
}

const segment = encodeURIComponent;

async function hexDigest(bytes: ArrayBuffer): Promise<string> {
  return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export function isPictureSize(width: number, height: number): boolean {
  return Number.isInteger(width) && Number.isInteger(height) && width >= 1 && height >= 1 && width <= MAX_PICTURE_SIDE && height <= MAX_PICTURE_SIDE && width * height <= MAX_PICTURE_AREA;
}

export async function readPicture(token: string, path: string, signal?: AbortSignal, types = PICTURE_TYPES): Promise<Picture> {
  if (!token) throw new Error("Open Home from the running Goblins controller.");
  const response = await fetch(`/v2${path}`, { signal, cache: "no-store", redirect: "error", headers: { "X-Goblins-Token": token } });
  if (!response.ok) {
    const refusal = errorSchema.safeParse(await response.json().catch(() => null));
    throw new ApiError(refusal.success ? refusal.data.error : `Request failed (${response.status}).`, response.status);
  }
  const width = Number(response.headers.get("x-goblins-image-width"));
  const height = Number(response.headers.get("x-goblins-image-height"));
  const digest = response.headers.get("x-goblins-sha256") ?? "";
  if (!types.includes(response.headers.get("content-type") ?? "") || !sha256.safeParse(digest).success || !isPictureSize(width, height)) {
    throw new Error("The controller returned a picture this screen does not understand.");
  }
  const blob = await response.blob();
  if (blob.size < 1 || blob.size > MAX_PICTURE_BYTES || (await hexDigest(await blob.arrayBuffer())) !== digest) throw new Error("The picture changed on its way here.");
  return { blob, width, height, sha256: digest };
}

export function createProjectClient(token: string) {
  const request = createRequester(token);
  const read = async <Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, path: string, signal?: AbortSignal) => checked(schema, await request(path, undefined, signal));
  const write = async <Output>(schema: z.ZodType<Output, z.ZodTypeDef, unknown>, path: string, body: unknown) => checked(schema, await request(path, body));
  const project = (projectId: string) => `/projects/${segment(projectId)}`;

  return {
    file: (projectId: string, path: string, signal?: AbortSignal) => read(fileContentSchema, `${project(projectId)}/file?path=${segment(path)}`, signal),
    picture: (projectId: string, path: string, signal?: AbortSignal) => readPicture(token, `${project(projectId)}/image?path=${segment(path)}`, signal, PROJECT_PICTURE_TYPES),
    changes: (projectId: string, signal?: AbortSignal) => read(changesSchema, `${project(projectId)}/changes`, signal),
    gates: async (projectId: string, signal?: AbortSignal) => (await read(z.object({ gates: boundedArray(gateSchema, 10_000) }), `${project(projectId)}/gates`, signal)).gates,
    commit: async (projectId: string, input: CommitInput) => (await write(z.object({ commit: commitRecordSchema }), `${project(projectId)}/commit`, input)).commit,
    ship: async (projectId: string, input: ShipInput) => (await write(z.object({ ship: shipRecordSchema }), `${project(projectId)}/ship`, { ...input, body: "", draft: true })).ship,
    merge: async (projectId: string, input: MergeInput) => (await write(z.object({ merge: mergeRecordSchema }), `${project(projectId)}/merge`, { ...input, auto: false, ready: true })).merge,
    history: (projectId: string, signal?: AbortSignal) => read(historySchema, `${project(projectId)}/history`, signal),
    commitDiff: (projectId: string, commitId: string, signal?: AbortSignal) => read(commitDiffSchema, `${project(projectId)}/history/${segment(commitId)}`, signal),
    commitFile: async (projectId: string, commitId: string, path: string, signal: AbortSignal) =>
      (await read(z.object({ content: z.string() }), `${project(projectId)}/history/${segment(commitId)}/file?path=${segment(path)}`, signal)).content,
    permissions: (projectId: string, signal?: AbortSignal) => read(permissionsSchema, `${project(projectId)}/permissions`, signal),
    saveFile: async (projectId: string, input: SaveInput) => (await write(z.object({ file: fileContentSchema }), `${project(projectId)}/file`, input)).file,
    notes: async (projectId: string, signal?: AbortSignal) => (await read(z.object({ notes: boundedArray(noteSchema, 500) }), `${project(projectId)}/notes`, signal)).notes,
    addNote: async (projectId: string, input: NoteInput) => (await write(z.object({ note: noteSchema }), `${project(projectId)}/notes`, input)).note,
  };
}
export type ProjectClient = ReturnType<typeof createProjectClient>;
