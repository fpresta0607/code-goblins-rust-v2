import { joinClasses } from "./join-classes";

/** A one-color picture drawn in the text color, so it holds in both themes. */
export function MaskedMark({ url, className, mark }: { url: string; className?: string; mark?: string }) {
  const mask = `url("${url}")`;
  return (
    <span
      aria-hidden="true"
      data-mark={mark}
      className={joinClasses("inline-block flex-none bg-current mask-contain mask-center mask-no-repeat", className ?? "size-icon-md")}
      style={{ maskImage: mask, WebkitMaskImage: mask }}
    />
  );
}
