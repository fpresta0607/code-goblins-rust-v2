import test from "node:test";
import assert from "node:assert/strict";
import { canFramePreview } from "./preview-frame.ts";

test("a preview is framed unless the desktop shell would hand its address to the system browser", () => {
  const cases: [string, boolean][] = [
    ["http://localhost:3000/", true],
    ["http://127.0.0.1:5173/", true],
    ["http://192.168.1.20:3000/", true],
    ["http://preview.example.com/", true],
    ["https://localhost:5173/", true],
    ["https://LOCALHOST.:5173/", true],
    ["https://app.localhost/", true],
    ["https://127.0.0.1:8443/", true],
    ["https://127.1/", true],
    ["https://0.0.0.0/", true],
    ["https://[::1]:8443/", true],
    ["https://[::]/", true],
    ["https://studio.local/", true],
    ["https://build.internal/", true],
    ["https://localhost.localdomain/", true],
    ["https://preview.example.com/", false],
    ["https://192.168.1.20:8443/", false],
    ["https://[2001:db8::7]/", false],
    ["https://localhost.example.com/", false],
  ];
  for (const [address, expected] of cases) {
    assert.equal(canFramePreview(new URL(address)), expected, address);
  }
});
