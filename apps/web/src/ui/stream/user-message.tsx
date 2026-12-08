export function UserMessage({ children }: { children: string }) {
  return (
    <p className="max-w-measure font-semibold">
      <span aria-hidden="true" className="mr-2 font-mono text-working">
        &gt;
      </span>
      {children}
    </p>
  );
}
