import { memo } from "react";
import Markdown, { type Components } from "react-markdown";

// A goblin's prose sits on the canvas with no bubble. Raw HTML and remote
// pictures are never rendered; a link opens outside the app.
const COMPONENTS: Components = {
  p: ({ children }) => <p className="max-w-measure">{children}</p>,
  h1: ({ children }) => <h3 className="max-w-measure text-lg font-semibold">{children}</h3>,
  h2: ({ children }) => <h3 className="max-w-measure text-lg font-semibold">{children}</h3>,
  h3: ({ children }) => <h3 className="max-w-measure font-semibold">{children}</h3>,
  h4: ({ children }) => <h4 className="max-w-measure font-semibold">{children}</h4>,
  h5: ({ children }) => <h5 className="max-w-measure font-semibold">{children}</h5>,
  h6: ({ children }) => <h6 className="max-w-measure font-semibold">{children}</h6>,
  ul: ({ children }) => <ul className="grid max-w-measure list-disc gap-1 pl-6">{children}</ul>,
  ol: ({ children }) => <ol className="grid max-w-measure list-decimal gap-1 pl-6">{children}</ol>,
  li: ({ children }) => <li>{children}</li>,
  a: ({ href, children }) => (
    <a href={href} target="_blank" rel="noreferrer" className="text-working underline">
      {children}
    </a>
  ),
  blockquote: ({ children }) => <blockquote className="m-0 grid max-w-measure gap-2 border-l-2 border-divider pl-3 text-muted">{children}</blockquote>,
  pre: ({ children }) => <pre className="m-0 max-w-full overflow-auto rounded-control bg-sunk px-3 py-2 font-mono text-xs leading-relaxed">{children}</pre>,
  code: ({ children }) => <code className="font-mono text-xs wrap-anywhere">{children}</code>,
  hr: () => <hr className="m-0 border-divider" />,
};

export const MarkdownText = memo(function MarkdownText({ text }: { text: string }) {
  return (
    <div className="grid grid-cols-1 gap-3">
      <Markdown skipHtml disallowedElements={["img"]} components={COMPONENTS}>
        {text}
      </Markdown>
    </div>
  );
});
