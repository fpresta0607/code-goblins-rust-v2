import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { ADDRESS_FORMAT_CHARACTERS, MAX_ADDRESS_LENGTH, MAX_TITLE_LENGTH } from "./browser-api.ts";
import { createRequester } from "./client.ts";
import { readPicture, type Picture } from "./project-api.ts";

export const SITE_PICTURE = { width: 640, height: 400 } as const;
export const MAX_SITE_PICTURE_BYTES = 192 * 1024;
const MAX_SITES = 24;
const MAX_GOBLINS = 64;
const CONTROL_CHARACTERS = /[\u0000-\u001f\u007f]/;

const time = z.number().int().nonnegative();
const plainText = (min: number, max: number) =>
  z
    .string()
    .min(min)
    .max(max)
    .refine((text) => !CONTROL_CHARACTERS.test(text));
const absent = <Schema extends z.ZodTypeAny>(schema: Schema) => schema.nullish().transform((value) => value ?? null);

const pictureSchema = z
  .object({ sha256: z.string().regex(/^[a-f0-9]{64}$/), width: z.literal(SITE_PICTURE.width), height: z.literal(SITE_PICTURE.height), taken_at_ms: time })
  .strict();
export type SitePicture = z.infer<typeof pictureSchema>;

const siteSchema = z
  .object({
    id: z.string().regex(/^[A-Za-z0-9._~-]{1,128}$/),
    project_id: z.string().min(1),
    quest_id: absent(z.string().min(1)),
    address: plainText(1, MAX_ADDRESS_LENGTH).refine((text) => !ADDRESS_FORMAT_CHARACTERS.test(text)),
    name: absent(plainText(1, MAX_TITLE_LENGTH)),
    name_from: z.enum(["profile", "page"]).nullable(),
    started_by: z.object({ kind: z.enum(["goblin", "terminal"]), id: z.string().min(1) }).strict(),
    goblins: boundedArray(z.string().min(1), MAX_GOBLINS),
    answers: z.boolean().nullable(),
    checked_at_ms: time,
    picture: pictureSchema.nullable(),
  })
  .strict()
  .refine((site) => (site.name === null) === (site.name_from === null));
export type Site = z.infer<typeof siteSchema>;

const listSchema = z.object({ scanned_at_ms: time, truncated: z.boolean(), sites: boundedArray(siteSchema, MAX_SITES) }).strict();

export type SiteList = { scannedAtMs: number; isTruncated: boolean; sites: Site[] };

export function readSites(value: unknown): SiteList {
  const list = listSchema.safeParse(value);
  if (!list.success) throw new Error("The controller returned sites this screen does not understand.");
  return { scannedAtMs: list.data.scanned_at_ms, isTruncated: list.data.truncated, sites: list.data.sites };
}

export function createSitesClient(token: string) {
  const request = createRequester(token);
  return {
    sites: async (signal?: AbortSignal) => readSites(await request("/browsers/sites", undefined, signal)),
    picture: async (digest: string, signal?: AbortSignal): Promise<Picture> => {
      const picture = await readPicture(token, `/browsers/sites/pictures/${encodeURIComponent(digest)}`, signal);
      const isSitePicture =
        picture.sha256 === digest && picture.blob.type === "image/jpeg" && picture.width === SITE_PICTURE.width && picture.height === SITE_PICTURE.height && picture.blob.size <= MAX_SITE_PICTURE_BYTES;
      if (!isSitePicture) throw new Error("The controller returned another picture than the site's.");
      return picture;
    },
  };
}
export type SitesClient = ReturnType<typeof createSitesClient>;
