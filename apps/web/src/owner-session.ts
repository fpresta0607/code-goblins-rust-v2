import { z } from "zod";

export const OWNER_TOKEN_KEY = "goblins-owner-token";
const SHELL_KEY = "goblins-shell";
const LAUNCH = "launch=";
const SHELL_MARK = "shell";

export type OwnerSession = { isOpen: true } | { isOpen: false; isShell: boolean };

export type OwnerPage = {
  location: Pick<Location, "hash" | "pathname" | "search">;
  history: Pick<History, "state" | "replaceState">;
  storage: Pick<Storage, "getItem" | "setItem" | "removeItem">;
  fetch: typeof fetch;
};

const redeemed = z.object({ token: z.string().min(1) });
let heldToken = "";
let isShell = false;
let isExpired = false;

export function ownerSessionRefused(): string {
  isExpired = true;
  return isShell ? "The engine restarted. Choose Reconnect." : "The engine restarted. Run goblinsd open.";
}

export function expiredSession() {
  if (!isExpired) return null;
  return isShell ? "shell" : "browser";
}

function browserPage(): OwnerPage {
  return { location: window.location, history: window.history, storage: window.sessionStorage, fetch: window.fetch.bind(window) };
}

function storeUnlessRefused(storage: OwnerPage["storage"], key: string, value: string | null) {
  try {
    if (value === null) storage.removeItem(key);
    else storage.setItem(key, value);
  } catch {
    return;
  }
}

function takeLaunch({ location, history }: OwnerPage) {
  const parts = location.hash.replace(/^#/, "").split("&").filter(Boolean);
  const code = parts.find((part) => part.startsWith(LAUNCH))?.slice(LAUNCH.length) ?? null;
  const isShell = parts.includes(SHELL_MARK);
  if (code !== null || isShell) {
    const kept = parts.filter((part) => !part.startsWith(LAUNCH) && part !== SHELL_MARK).join("&");
    history.replaceState(history.state, "", `${location.pathname}${location.search}${kept ? `#${kept}` : ""}`);
  }
  return { code, isShell };
}

async function redeem(page: OwnerPage, code: string): Promise<string | null> {
  try {
    const response = await page.fetch("/v2/launch", {
      method: "POST",
      cache: "no-store",
      redirect: "error",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code }),
    });
    if (!response.ok) return null;
    const answer = redeemed.safeParse(await response.json());
    return answer.success ? answer.data.token : null;
  } catch {
    return null;
  }
}

async function isRefused(page: OwnerPage, token: string): Promise<boolean> {
  try {
    const response = await page.fetch("/v2/resources", { cache: "no-store", redirect: "error", headers: { "X-Goblins-Token": token } });
    return response.status === 403;
  } catch {
    return false;
  }
}

async function findToken(page: OwnerPage, code: string | null): Promise<string | null> {
  if (code !== null) {
    storeUnlessRefused(page.storage, OWNER_TOKEN_KEY, null);
    const token = await redeem(page, code);
    if (token !== null) storeUnlessRefused(page.storage, OWNER_TOKEN_KEY, token);
    return token;
  }
  const stored = page.storage.getItem(OWNER_TOKEN_KEY);
  if (stored === null || !(await isRefused(page, stored))) return stored;
  storeUnlessRefused(page.storage, OWNER_TOKEN_KEY, null);
  return null;
}

export async function openOwnerSession(page: OwnerPage = browserPage()): Promise<OwnerSession> {
  heldToken = "";
  const launch = takeLaunch(page);
  if (launch.isShell) storeUnlessRefused(page.storage, SHELL_KEY, SHELL_MARK);
  isExpired = false;
  isShell = launch.isShell || page.storage.getItem(SHELL_KEY) === SHELL_MARK;
  const token = await findToken(page, launch.code);
  if (token === null) return { isOpen: false, isShell };
  heldToken = token;
  return { isOpen: true };
}

export function ownerToken(): string {
  return heldToken;
}
