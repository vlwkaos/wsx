// What the Files page makes of a file it does not show as text (web/file-read.js). No browser; run by
// interact.rs with `node --test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { settle, unshown } from "../web/file-read.js";

const bytes = (count) => `${(count / 1024 / 1024).toFixed(1)} MB`;

// A page over 1 MiB of text once drew its frame (the answer was a 413); it still does.
test("a page over the text limit keeps its token and view, and its Source says why", () => {
  const long = { path: "a.html", binary: true, size: 2 * 1024 * 1024, kind: null, too_long: true };
  const view = settle(true, long, "tok", bytes);
  assert.equal(view.pageToken, "tok");
  assert.ok(!view.binary, "the card must not replace the page");
  assert.match(view.sourceError, /too long to show here/);
  assert.equal(settle(true, long, null, bytes).binary, true);
});

test("a text file too long and a file that is not text are told apart", () => {
  assert.equal(unshown({ size: 2 * 1024 * 1024, too_long: true }, bytes), "2.0 MB of text, too long to show here (over 1 MiB)");
  assert.equal(unshown({ size: 3 * 1024 * 1024, too_long: false }, bytes), "3.0 MB · not text, so not shown here");
});
