import type { ReactNode } from "react";

type ShowExplainProps = {
  title: string;
  body: string;
  children?: ReactNode;
};

export function ShowExplain({ title, body, children }: ShowExplainProps) {
  return (
    <div className="grid grid-cols-1 gap-2">
      <h3 className="leading-snug font-semibold">{title}</h3>
      <p className="max-w-measure leading-relaxed whitespace-pre-line">{body}</p>
      {children}
    </div>
  );
}
