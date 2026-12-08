import { Fragment, type ReactNode } from "react";

type StageGraphProps<Stage extends { id: string }> = {
  rows: readonly (readonly Stage[])[];
  renderStage: (stage: Stage) => ReactNode;
};

export function StageGraph<Stage extends { id: string }>({ rows, renderStage }: StageGraphProps<Stage>) {
  return rows.map((row) => (
    <div key={row.map((stage) => stage.id).join()} className={row.length > 1 ? "grid w-full grid-cols-2 gap-2" : "w-full"}>
      {row.map((stage) => (
        <Fragment key={stage.id}>{renderStage(stage)}</Fragment>
      ))}
    </div>
  ));
}
