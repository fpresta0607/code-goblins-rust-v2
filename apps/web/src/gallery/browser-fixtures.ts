import type { Driver } from "../browser-api";
import { actingView, openTarget, statusLine, type BrowserStatus } from "../shell/browser-model";
import type { ActingView, BrowserLineView } from "../ui/browser/browser-types";

const PIP = { name: "Pip", persona: "builder", state: "working" } as const;
const driver = (who: Driver["who"], tool: string | null, refused = 0): Driver => ({ type: "driver", who, chat_id: "pip-chat", tool, refused });
const acting = (shown: Driver): ActingView => actingView(shown, () => PIP);

function lineOf(status: BrowserStatus): BrowserLineView {
  const line = statusLine(status);
  if (!line) throw new Error("A live browser shows no line.");
  return line;
}

function refusalOf(address: string): string {
  const target = openTarget(address);
  if (target.kind === "open") throw new Error("This address opens.");
  return target.reason;
}

export const SAMPLE_ADDRESS = "http://localhost:3000/login";
export const FILE_ADDRESS = "file:///etc/hosts";
export const PIP_CLICKING = acting(driver("goblin", "browser_click"));
export const NOBODY = acting(driver("nobody", null));
export const YOU = acting(driver("owner", null));
export const YOU_REFUSING = acting(driver("owner", "browser_click", 2));
export const FILE_REFUSAL = refusalOf(FILE_ADDRESS);
export const ENGINE_ADDRESS = "http://127.0.0.1:49000/";
export const ENGINE_REFUSAL = "The engine's own address does not open here";

export const LINES = {
  opening: lineOf({ kind: "opening" }),
  unserved: lineOf({ kind: "unserved" }),
  stopped: lineOf({ kind: "stopped" }),
  closed: lineOf({ kind: "closed", reason: "the session ended" }),
  lost: lineOf({ kind: "lost" }),
  refused: lineOf({ kind: "refused", message: "Unexpected browser message" }),
};
