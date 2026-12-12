import { z } from "zod";
import { boundedArray } from "./bounded-array.ts";
import { createRequester } from "./client.ts";
import { isPlainLine } from "./overlap-api.ts";

const MAX_LINE_BYTES = 2048;
const MAX_TEXT_CHARS = 64 * 1024;
const MAX_DIFF_CHARS = 512 * 1024;
const MAX_ROWS = 2000;

const id = z.string().regex(/^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,128}$/);
const line = z.string().refine((text) => isPlainLine(text, MAX_LINE_BYTES));
const webAddress = z.string().refine((address) => address.startsWith("https://") && isPlainLine(address, MAX_LINE_BYTES));
const count = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);
const moment = z.string().refine((text) => !Number.isNaN(Date.parse(text)));
const fetchedAt = z.number().int().nonnegative().nullable();
const checks = z.enum(["passed", "failed", "pending"]);
const whose = z.enum(["mine", "goblins", "others"]);

const pullRequestSchema = z
  .object({
    project_id: id,
    repository: line,
    number: count.min(1),
    title: line,
    state: z.enum(["open", "merged", "closed"]),
    is_draft: z.boolean(),
    url: webAddress,
    author: line.nullable(),
    head_branch: line,
    updated_at: moment,
    additions: count,
    deletions: count,
    checks: checks.nullable(),
    whose,
    quest: id.nullable(),
  })
  .strict();
export type PullRequest = z.infer<typeof pullRequestSchema>;

const issueSchema = z
  .object({
    project_id: id,
    repository: line,
    number: count.min(1),
    title: line,
    state: z.enum(["open", "merged", "closed"]),
    url: webAddress,
    author: line.nullable(),
    updated_at: moment,
    labels: boundedArray(line, 10),
    comments: count,
    whose,
  })
  .strict();
export type Issue = z.infer<typeof issueSchema>;

export type Listed<Row> = { rows: Row[]; fetchedAtMs: number | null; error: string | null };

const pullRequestsSchema = z.object({ pull_requests: boundedArray(pullRequestSchema, MAX_ROWS), fetched_at_ms: fetchedAt, error: line.nullable() }).strict();
const issuesSchema = z.object({ issues: boundedArray(issueSchema, MAX_ROWS), fetched_at_ms: fetchedAt, error: line.nullable() }).strict();
const listingSchema = z
  .object({ pull_requests: boundedArray(pullRequestSchema, MAX_ROWS), issues: boundedArray(issueSchema, MAX_ROWS), fetched_at_ms: fetchedAt, error: line.nullable() })
  .strict();

const checkLineSchema = z.object({ name: line, result: checks, url: webAddress.nullable() }).strict();
export type CheckLine = z.infer<typeof checkLineSchema>;
const commentSchema = z.object({ author: line.nullable(), body: z.string().max(MAX_TEXT_CHARS), created_at: moment, url: webAddress }).strict();
export type PullRequestComment = z.infer<typeof commentSchema>;
const pageSchema = z
  .object({
    row: pullRequestSchema,
    body: z.string().max(MAX_TEXT_CHARS),
    head: z.string().regex(/^[0-9a-f]{40}(?:[0-9a-f]{24})?$/),
    deploy_url: webAddress.nullish(),
    checks: boundedArray(checkLineSchema, 50),
    comments: boundedArray(commentSchema, 30),
    diff: z.string().max(MAX_DIFF_CHARS).nullable(),
  })
  .strict();
export type PullRequestPage = z.infer<typeof pageSchema>;
const pageReadSchema = z.object({ page: pageSchema.nullable(), fetched_at_ms: fetchedAt, error: line.nullable() }).strict();
export type PageRead = { page: PullRequestPage | null; fetchedAtMs: number | null; error: string | null };

function parsed<Schema extends z.ZodTypeAny>(schema: Schema, value: unknown, what: string): z.infer<Schema> {
  const reply = schema.safeParse(value);
  if (!reply.success) throw new Error(`The controller returned ${what} this screen does not understand.`);
  return reply.data;
}

export function readPullRequests(value: unknown): Listed<PullRequest> {
  const reply = parsed(pullRequestsSchema, value, "pull requests");
  return { rows: reply.pull_requests, fetchedAtMs: reply.fetched_at_ms, error: reply.error };
}

export function readIssues(value: unknown): Listed<Issue> {
  const reply = parsed(issuesSchema, value, "issues");
  return { rows: reply.issues, fetchedAtMs: reply.fetched_at_ms, error: reply.error };
}

export function readPageRead(value: unknown, projectId: string, number: number): PageRead {
  const reply = parsed(pageReadSchema, value, "a pull request");
  if (reply.page && (reply.page.row.project_id !== projectId || reply.page.row.number !== number)) throw new Error("The controller returned another pull request than the one asked for.");
  return { page: reply.page, fetchedAtMs: reply.fetched_at_ms, error: reply.error };
}

export function createGitHostingClient(token: string) {
  const request = createRequester(token);
  return {
    pullRequests: async (signal?: AbortSignal) => readPullRequests(await request("/git/pull-requests", undefined, signal)),
    issues: async (signal?: AbortSignal) => readIssues(await request("/git/issues", undefined, signal)),
    pullRequest: async (projectId: string, number: number, signal?: AbortSignal) =>
      readPageRead(await request(`/git/pull-requests/${encodeURIComponent(projectId)}/${number}`, undefined, signal), projectId, number),
    pullRequestFile: async (projectId: string, number: number, head: string, path: string, signal: AbortSignal) => {
      const url = `/git/pull-requests/${encodeURIComponent(projectId)}/${number}/file?${new URLSearchParams({ head, path })}`;
      return parsed(z.object({ content: z.string() }), await request(url, undefined, signal), "a review file").content;
    },
    refresh: async () => parsed(listingSchema, await request("/git/refresh", {}), "a refresh"),
  };
}
export type GitHostingClient = ReturnType<typeof createGitHostingClient>;
