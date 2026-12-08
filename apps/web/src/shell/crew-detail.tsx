import { Icon } from "../Icon";
import { HarnessMark } from "../ui/harness-mark";
import type { CrewMember } from "./crew-model";

/** A goblin's second line: its role, then its repository and harness when the controller reports them. */
export function CrewDetail({ member }: { member: Pick<CrewMember, "roleName" | "repository" | "harness"> }) {
  return (
    <>
      {member.roleName}
      {member.repository && (
        <span className="inline-flex items-center gap-1">
          <Icon name="repo" className="size-3" />
          {member.repository}
        </span>
      )}
      {member.harness && <HarnessMark harness={member.harness} className="ml-1 size-3" />}
    </>
  );
}
