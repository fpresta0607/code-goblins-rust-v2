/** One shortcut: its keys as caps, then what it does. */
export function KeyHint({ keys, label }: { keys: readonly string[]; label: string }) {
  return (
    <li className="flex min-h-control-md items-center gap-2">
      {keys.map((key) => (
        <kbd key={key} className="inline-grid h-6 min-w-6 place-items-center rounded-control bg-tint px-2 font-mono text-xs leading-none font-medium">
          {key}
        </kbd>
      ))}
      <span className="ml-2 text-muted">{label}</span>
    </li>
  );
}
