type ShowPictureProps = {
  url: string | null;
  alt: string;
  width: number;
  height: number;
  label?: string;
  onOpen?: () => void;
};

export function ShowPicture({ url, alt, width, height, label, onOpen }: ShowPictureProps) {
  const frame = {
    className: "block max-w-full overflow-hidden rounded-surface bg-sunk p-2 ring-1 ring-divider",
    style: { aspectRatio: `${width} / ${height}`, width: `calc(var(--show-height) * ${width / height})` },
  };
  const picture = url && <img src={url} alt={alt} width={width} height={height} draggable={false} className="block size-full rounded-control object-contain" />;
  return (
    <figure data-picture className="m-0 grid min-w-0 grid-cols-1 gap-1">
      {label && <figcaption className="text-xs text-muted">{label}</figcaption>}
      {onOpen ? (
        <button type="button" aria-label={`Open ${label ?? alt}`} onClick={onOpen} {...frame}>
          {picture}
        </button>
      ) : (
        <span {...frame}>{picture}</span>
      )}
    </figure>
  );
}
