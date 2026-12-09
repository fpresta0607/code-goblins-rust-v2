import { useMemo, useState } from "react";
import { createPhoneClient, type PhonePairing } from "../phone-api";
import { useOperationPress } from "../use-operation-press";
import { isPairingLive } from "./phone-model";
import { useServedPoll } from "./use-served-poll";
import { POLL_INTERVAL_MS } from "./use-shell-data";

type PhoneScope = "setup" | "pair" | "revoke";

export function usePhoneSettings(token: string) {
  const client = useMemo(() => createPhoneClient(token), [token]);
  const served = useServedPoll(client.phone, POLL_INTERVAL_MS);
  const operation = useOperationPress<PhoneScope>();
  const [pairing, setPairing] = useState<PhonePairing | null>(null);
  const [revokingId, setRevokingId] = useState<string | null>(null);
  const now = Date.now();
  const devices = served.state.status === "ready" ? served.state.data.devices : [];
  const isPairingShown = pairing !== null && isPairingLive(pairing, devices, now);
  if (pairing !== null && !isPairingShown) setPairing(null);
  const { refresh } = served;
  const failureOf = (scope: PhoneScope) => (operation.failure?.scope === scope ? operation.failure.message : "");

  const setUp = (origin: string, port: number) =>
    operation.press({ key: `setup:${origin}:${port}`, scope: "setup" }, async () => {
      try {
        await client.setUp(origin, port);
      } finally {
        refresh();
      }
    });
  const pair = (label: string) => {
    void operation.press({ key: `pair:${label}`, scope: "pair" }, async () => {
      setPairing(await client.pair(label));
      refresh();
    });
  };
  const revoke = (deviceId: string) => {
    setRevokingId(deviceId);
    void operation.press({ key: `revoke:${deviceId}`, scope: "revoke" }, async () => {
      try {
        await client.revoke(deviceId);
      } finally {
        refresh();
      }
    });
  };

  return {
    state: served.state,
    staleError: served.staleError,
    refresh,
    now,
    pairing: isPairingShown ? pairing : null,
    isBusy: operation.busy !== null,
    setupFailure: failureOf("setup"),
    pairFailure: failureOf("pair"),
    revokeFailure: revokingId !== null && failureOf("revoke") ? { deviceId: revokingId, message: failureOf("revoke") } : null,
    setUp,
    pair,
    revoke,
    hidePairing: () => setPairing(null),
  };
}
