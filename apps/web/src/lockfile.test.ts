import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

type LockPackage = { dependencies?: Record<string, string>; optionalDependencies?: Record<string, string>; peerDependencies?: Record<string, string> };
type Lockfile = { packages: Record<string, LockPackage> };

// npm on Windows drops lock entries for packages only other platforms install,
// which makes `npm ci` fail on the Linux build. This has happened twice.
test("every dependency a locked package names has its own lock entry", async () => {
  const lockfile = JSON.parse(await readFile(new URL("../package-lock.json", import.meta.url), "utf8")) as Lockfile;
  const missing: string[] = [];

  for (const [path, entry] of Object.entries(lockfile.packages)) {
    if (path === "") continue;
    for (const name of Object.keys(entry.dependencies ?? {})) {
      let scope = path;
      let isFound = false;
      while (!isFound) {
        if (`${scope}/node_modules/${name}` in lockfile.packages) isFound = true;
        const cut = scope.lastIndexOf("/node_modules/");
        if (isFound || cut < 0) break;
        scope = scope.slice(0, cut);
      }
      if (!isFound && !(`node_modules/${name}` in lockfile.packages)) missing.push(`${path} needs ${name}`);
    }
  }

  assert.deepEqual(missing, []);
});
