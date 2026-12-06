import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "./client.ts";
import {
  completeDelivery,
  deliveryOperation,
  readDelivery,
  releaseRejectedDelivery,
} from "./delivery-journal.ts";

test("delivery correlation survives reload without storing request content or replaying effects", async () => {
  const storage = new Map<string, string>();
  const descriptor = Object.getOwnPropertyDescriptor(
    globalThis,
    "localStorage",
  );
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      getItem: (key: string) => storage.get(key) || null,
      setItem: (key: string, value: string) => storage.set(key, value),
    },
  });
  try {
    const payload = {
      branch: "feature/example",
      message: "Private commit content",
      expected_fingerprint: "tree-one",
    };
    const first = await deliveryOperation("project", "commit", payload);
    assert.equal(readDelivery("project").commit?.id, first);
    assert.equal(await deliveryOperation("project", "commit", payload), first);
    assert.ok(![...storage.values()].join("").includes(payload.message));
    assert.ok(![...storage.values()].join("").includes(payload.branch));
    await assert.rejects(
      deliveryOperation("project", "commit", {
        ...payload,
        message: "Different",
      }),
      /outcome has not been confirmed/,
    );
    await releaseRejectedDelivery(
      "project",
      "commit",
      new Error("network ended"),
      async () => {
        throw new ApiError("not found", 404);
      },
    );
    assert.equal(readDelivery("project").commit?.complete, false);
    await releaseRejectedDelivery(
      "project",
      "commit",
      new ApiError("bad branch", 400),
      async () => {
        throw new ApiError("not found", 404);
      },
    );
    assert.equal(readDelivery("project").commit?.complete, true);
    const next = await deliveryOperation("project", "commit", {
      ...payload,
      message: "Different",
    });
    assert.notEqual(next, first);
    completeDelivery("project", "commit", next);
  } finally {
    if (descriptor)
      Object.defineProperty(globalThis, "localStorage", descriptor);
    else Reflect.deleteProperty(globalThis, "localStorage");
  }
});
