export type Freshness = { state: "recent" | "stale" | "unknown" | "disconnected"; ageSeconds: number | null };

/** Classify the timestamp rather than equating a cached measurement with live use. */
export function resourceFreshness(measuredAt: number, now: number, connected: boolean, maximumAge = 10_000): Freshness {
  const valid = Number.isFinite(measuredAt) && measuredAt > 0 && Number.isFinite(now) && now >= measuredAt;
  const age = valid ? now - measuredAt : null;
  const ageSeconds = age === null ? null : Math.floor(age / 1000);
  if (!connected) return { state: "disconnected", ageSeconds };
  if (age === null) return { state: "unknown", ageSeconds: null };
  return { state: age > maximumAge ? "stale" : "recent", ageSeconds };
}
