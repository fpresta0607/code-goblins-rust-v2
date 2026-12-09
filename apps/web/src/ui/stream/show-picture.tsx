type ShowPictureProps = {
  url: string | null;
  alt: string;
  width: number;
  height: number;
  label?: string;
  onOpen?: () => void;
};

const FRAME_CLASSES = "block w-fit max-w-full overflow-hidden rounded-surface bg-sunk p-2 ring-1 ring-divider";

export function ShowPicture({ url, alt, width, height, label, onOpen }: ShowPictureProps) {
  const size = { aspectRatio: `${width} / ${height}`, width: `calc((var(--show-height) - 2 * var(--space-2)) * ${width / height})` };
  const picture = url ? (
    <img src={url} alt={alt} width={width} height={height} draggable={false} style={size} className="block h-auto max-w-full rounded-control object-contain" />
  ) : (
    <span aria-hidden="true" style={size} className="block max-w-full" />
  );
  return (
    <figure data-picture className="m-0 grid min-w-0 grid-cols-1 gap-1">
      {label && <figcaption className="text-xs text-muted">{label}</figcaption>}
      {onOpen ? (
        <button type="button" aria-label={`Open ${label ?? alt}`} onClick={onOpen} className={FRAME_CLASSES}>
          {picture}
        </button>
      ) : (
        <span className={FRAME_CLASSES}>{picture}</span>
      )}
    </figure>
  );
}
