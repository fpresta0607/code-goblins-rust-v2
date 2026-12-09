import test from "node:test";
import assert from "node:assert/strict";
import { isFollowingAfterScroll } from "./use-follow-scroll.ts";

const CASES: readonly (readonly [string, Parameters<typeof isFollowingAfterScroll>[0], boolean])[] = [
  ["a follow to the end whose event arrives after the stream grew again", { wasFollowing: true, previousTop: 458, top: 593, height: 1559, clientHeight: 832 }, true],
  ["the reader scrolling up from the end", { wasFollowing: true, previousTop: 727, top: 600, height: 1559, clientHeight: 832 }, false],
  ["the reader scrolling up only a little", { wasFollowing: true, previousTop: 727, top: 715, height: 1559, clientHeight: 832 }, true],
  ["the reader scrolling back down to the end", { wasFollowing: false, previousTop: 300, top: 720, height: 1559, clientHeight: 832 }, true],
  ["the reader scrolling down but not to the end", { wasFollowing: false, previousTop: 300, top: 500, height: 1559, clientHeight: 832 }, false],
  ["the stream shrinking under a reader at the end", { wasFollowing: true, previousTop: 727, top: 500, height: 1332, clientHeight: 832 }, true],
];

for (const [name, scroll, expected] of CASES) {
  test(`${name} ${expected ? "keeps" : "stops"} following`, () => {
    assert.equal(isFollowingAfterScroll(scroll), expected);
  });
}
