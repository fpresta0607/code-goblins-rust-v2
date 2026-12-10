import { z } from "zod";
import { createRequester } from "./client.ts";

const folderSchema = z.object({ path: z.string().min(1), shown: z.string().min(1) });
export type Folder = z.infer<typeof folderSchema>;

export const placesSchema = z.object({
  suggested: folderSchema.nullable(),
  /** The folder the engine makes when there is none. */
  new_folder: folderSchema,
  shortcuts: z.array(folderSchema.extend({ name: z.string().min(1) })),
});
export type Places = z.infer<typeof placesSchema>;

const entrySchema = folderSchema.extend({
  name: z.string().min(1),
  /** Set for a Git repository: when it last changed. */
  changed_at_ms: z.number().int().nonnegative().nullable(),
});
export type FolderEntry = z.infer<typeof entrySchema>;

export const contentsSchema = z.object({
  folder: folderSchema,
  parent: folderSchema.nullable(),
  folders: z.array(entrySchema),
  is_truncated: z.boolean(),
});
export type FolderContents = z.infer<typeof contentsSchema>;

const madeSchema = z.object({ folder: folderSchema });

export function createFolderClient(token: string) {
  const request = createRequester(token);
  const checked = <Output>(schema: z.ZodType<Output>, value: unknown): Output => {
    const result = schema.safeParse(value);
    if (!result.success) throw new Error("The controller returned folders this screen does not understand.");
    return result.data;
  };
  return {
    places: async (signal?: AbortSignal) => checked(placesSchema, await request("/project-folders", undefined, signal)),
    contents: async (path: string, signal?: AbortSignal) => checked(contentsSchema, await request(`/project-folders/contents?path=${encodeURIComponent(path)}`, undefined, signal)),
    createDefault: async () => checked(madeSchema, await request("/project-folders/default", {})).folder,
    start: async (folder: string, name: string) => checked(madeSchema, await request("/project-folders/start", { folder, name })).folder,
  };
}
export type FolderClient = ReturnType<typeof createFolderClient>;
