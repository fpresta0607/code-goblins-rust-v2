import { BlockMeter } from "./stream/block-meter";

export type CrewFaceView = { kind: "progress"; stepsDone: number | null; stepsTotal: number | null; stage: string | null } | { kind: "explain"; title: string };

export function CrewFace({ face }: { face: CrewFaceView }) {
  if (face.kind === "explain") {
    return <span className="p-3 text-center text-sm leading-snug font-semibold wrap-anywhere">{face.title}</span>;
  }
  const { stepsDone, stepsTotal, stage } = face;
  return (
    <span className="grid justify-items-center gap-2 p-3 text-center">
      {stepsDone !== null && stepsTotal !== null && (
        <>
          <BlockMeter lit={Array.from({ length: stepsTotal }, (_, index) => index < stepsDone)} label={`${stepsDone} of ${stepsTotal} steps done`} />
          <span className="text-md leading-none font-semibold">{`${stepsDone} of ${stepsTotal}`}</span>
        </>
      )}
      {stage && <span className="text-sm font-semibold wrap-anywhere">{stage}</span>}
    </span>
  );
}
