import { Fragment, useEffect, useState } from "react";
import { Icon } from "../../Icon";
import type { SignInForward } from "../../settings-api";
import { IconButton } from "../icon-button";
import { linkHost } from "../sign-in-outcome";
import { StateLine } from "../state-line";

const STEP_CLASSES = "flex min-h-control-lg items-center gap-3";
const NUMBER_CLASSES = "w-4 flex-none font-display text-lg leading-none text-muted";

export function SignInLinkRow({ url, number, forward, onOpen }: { url: string; number: number; forward?: SignInForward; onOpen?: () => void }) {
  const desktop = forward?.is_wsl ? window.__TAURI_INTERNALS__ : undefined;
  const attempt = forward?.is_blocked ? undefined : forward?.attempt;
  const [status, setStatus] = useState<"opening" | "ready" | "failed">("opening");
  const [copyError, setCopyError] = useState(false);
  useEffect(() => {
    if (!desktop || !attempt) return;
    void desktop.invoke("forward_sign_in", { attempt }).then(
      () => setStatus("ready"),
      () => setStatus("failed"),
    );
  }, [desktop, attempt]);
  const host = linkHost(url);
  const loopback = forward?.loopback === "::1" ? "[::1]" : "127.0.0.1";
  const binds = forward?.is_localhost ? ["127.0.0.1", "[::1]"] : [loopback];
  const command = forward && !forward.is_wsl && `ssh -N -o ExitOnForwardFailure=yes ${binds.map((bind) => `-L ${bind}:${forward.port}:${loopback}:${forward.port}`).join(" ")} ${forward.host}`;
  const isBlocked = forward?.is_blocked || (desktop && status === "failed");
  const canOpen = !isBlocked && (!forward?.is_wsl || status === "ready");
  return (
    <>
      {forward && (
        <li aria-label="Forwarded connection" className="grid min-w-0 gap-1">
          {isBlocked ? (
            <StateLine kind="error" text={`Could not verify port ${forward.port} for this sign-in`} />
          ) : forward.is_wsl && !desktop ? (
            <StateLine kind="note" text={`Use the Windows desktop app to forward port ${forward.port}`} />
          ) : desktop && status === "opening" ? (
            <StateLine kind="loading" text={`Forwarding port ${forward.port}`} />
          ) : desktop && status === "ready" ? (
            <StateLine kind="note" text={`Port ${forward.port} forwarded to WSL`} />
          ) : command && (
            <>
              <StateLine kind="note" text={`Port ${forward.port} needs a forwarded connection`} />
              <div className="flex items-center gap-2">
                <code className="min-w-0 flex-1 font-mono text-xs wrap-anywhere">{command}</code>
                <IconButton icon="copy" label="Copy command" onClick={() => void navigator.clipboard.writeText(command).then(() => setCopyError(false), () => setCopyError(true))} />
              </div>
              {copyError && <StateLine kind="error" text="Not copied" />}
            </>
          )}
        </li>
      )}
      {canOpen && (
        <li data-feature="sign-in-link" className={STEP_CLASSES}>
          <span className={NUMBER_CLASSES}>{number}</span>
          <span className="min-w-0 flex-1 font-semibold wrap-anywhere">
            {host.split(".").map((label, index) => (
              <Fragment key={index}>
                {index > 0 && <wbr />}
                {index > 0 && "."}
                {label}
              </Fragment>
            ))}
          </span>
          <a
            href={url}
            target="_blank"
            rel="noopener noreferrer"
            aria-label={`Open ${host}`}
            onClick={onOpen}
            className="inline-flex h-control-md flex-none items-center gap-1 rounded-control px-3 font-semibold text-text no-underline hover:bg-tint"
          >
            <Icon name="external" />
            Open
          </a>
          <IconButton icon="copy" label="Copy address" onClick={() => void navigator.clipboard.writeText(url)} />
        </li>
      )}
    </>
  );
}
