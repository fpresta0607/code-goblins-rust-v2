import { Icon } from "../Icon";
import { HarnessMark } from "./harness-mark";

type GoblinMetaProps = {
  goblinName: string;
  repository: string;
  harness: string;
};

export function GoblinMeta({ goblinName, repository, harness }: GoblinMetaProps) {
  return (
    <>
      {goblinName}
      <Icon name="repo" className="size-3" />
      {repository}
      <HarnessMark harness={harness} className="ml-1 size-3" />
    </>
  );
}
