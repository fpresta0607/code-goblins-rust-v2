import { Fragment } from "react";
import { Icon } from "../../Icon";
import { IconButton } from "../icon-button";
import { linkHost } from "../sign-in-outcome";

const STEP_CLASSES = "flex min-h-control-lg items-center gap-3";
const NUMBER_CLASSES = "w-4 flex-none font-display text-lg leading-none text-muted";

export function SignInLinkRow({ url, number, onOpen }: { url: string; number: number; onOpen?: () => void }) {
  const host = linkHost(url);
  return (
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
        className="inline-flex h-control-md flex-none items-center gap-1 rounded-control px-3 font-semibold text-text no-underline transition-colors hover:bg-tint motion-reduce:transition-none"
      >
        <Icon name="external" />
        Open
      </a>
      <IconButton icon="copy" label="Copy address" onClick={() => void navigator.clipboard.writeText(url)} />
    </li>
  );
}
