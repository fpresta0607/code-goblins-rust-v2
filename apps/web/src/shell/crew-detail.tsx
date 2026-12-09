import { Icon } from "../Icon";
import { HarnessMark } from "../ui/harness-mark";
import { nameOrRole, type CrewMember } from "./crew-model";

/** A goblin's second line: its name, then its repository and harness when the controller reports them. */
export function CrewDetail({ member }: { member: Pick<CrewMember, "goblinName" | "roleName" | "repository" | "harness"> }) {
  return (
    <>
      {nameOrRole(member)}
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
