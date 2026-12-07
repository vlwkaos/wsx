// When the typing bubble joins the lead's last bubble (web/lib.js `leadSpeaksLast`): only with the
// lead's own bubble as the chat's last row. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    const vendored = /^\\.\\/(preact|preact-hooks|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
const { leadSpeaksLast } = await import("../web/lib.js");

const lead = { kind: "message", author: "manager" };
const owner = { kind: "message", author: "owner" };

test("the typing bubble joins the lead's bubble when it is the last row", () => {
  assert.equal(leadSpeaksLast([owner, lead]), true);
});

test("an owner message after the lead's bubble, sent or still sending, keeps the name", () => {
  assert.equal(leadSpeaksLast([owner, lead, owner]), false);
  assert.equal(leadSpeaksLast([lead, { ...owner, key: "sending", pending: true }]), false);
});

test("no rows, a muted line or another chat's bubble last keeps the name", () => {
  assert.equal(leadSpeaksLast([]), false);
  assert.equal(leadSpeaksLast([lead, { kind: "quiet", author: "manager" }]), false);
  assert.equal(leadSpeaksLast([lead, { kind: "message", author: "peer:other" }]), false);
});
