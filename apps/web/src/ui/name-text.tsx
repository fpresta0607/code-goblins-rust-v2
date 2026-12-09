import type { Name } from "./phrase";

export function NameText({ name }: { name: Name }) {
  return (
    <>
      <bdi className="wrap-anywhere">{name.name}</bdi>
      {name.tell !== undefined && (
        <>
          {" "}
          <bdi className="text-muted wrap-anywhere">{name.tell}</bdi>
        </>
      )}
    </>
  );
}
