export type LayeredStage = { id: string; dependsOn: readonly string[] };

export function stageLayers<Stage extends LayeredStage>(stages: readonly Stage[]): Stage[][] {
  const layerById = new Map<string, number>();
  const rows: Stage[][] = [];
  for (const stage of stages) {
    const layer = stage.dependsOn.reduce((deepest, id) => Math.max(deepest, (layerById.get(id) ?? -1) + 1), 0);
    layerById.set(stage.id, layer);
    rows[layer] = [...(rows[layer] ?? []), stage];
  }
  return rows;
}
