#!/usr/bin/env node
// A software WebAuthn authenticator for scripts/web_passkeys.py: an ES256 key with its user
// verified, as a phone's passkey answers (docs/secrets.md "Proof"). It owns its key in <keyfile>;
// `forge` signs with a key the device never registered, as a server that holds no device key would.
// Usage: node webauthn-fixture.mjs register <keyfile> <origin> <code>
//        node webauthn-fixture.mjs assert <keyfile> <origin> <challenge> [forge]
import crypto from "node:crypto";
import fs from "node:fs";

const [mode, keyfile, origin, challenge, forge] = process.argv.slice(2);
const b64 = (bytes) => Buffer.from(bytes).toString("base64url");
const sha256 = (bytes) => crypto.createHash("sha256").update(bytes).digest();
const counter = (count) => { const bytes = Buffer.alloc(4); bytes.writeUInt32BE(count); return bytes; };
// rpIdHash, flags (user present, user verified), counter.
const authData = (count) => Buffer.concat([sha256(new URL(origin).hostname), Buffer.from([0x05]), counter(count)]);
const ec = () => crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });

if (mode === "register") {
  const { privateKey, publicKey } = ec();
  const id = crypto.randomBytes(16);
  fs.writeFileSync(keyfile, JSON.stringify({ key: privateKey.export({ format: "jwk" }), id: b64(id), counter: 0 }));
  const client = Buffer.from(JSON.stringify({ type: "webauthn.create", challenge: b64(Buffer.from(challenge)), origin }));
  console.log(JSON.stringify({
    credential_id: b64(id),
    client_data_json: b64(client),
    authenticator_data: b64(authData(0)),
    public_key: b64(publicKey.export({ type: "spki", format: "der" })),
  }));
} else if (mode === "assert") {
  const state = JSON.parse(fs.readFileSync(keyfile, "utf8"));
  state.counter += 1;
  fs.writeFileSync(keyfile, JSON.stringify(state));
  const key = forge ? ec().privateKey : crypto.createPrivateKey({ key: state.key, format: "jwk" });
  const client = Buffer.from(JSON.stringify({ type: "webauthn.get", challenge, origin }));
  const data = authData(state.counter);
  console.log(JSON.stringify({
    credential_id: state.id,
    client_data_json: b64(client),
    authenticator_data: b64(data),
    signature: b64(crypto.sign("sha256", Buffer.concat([data, sha256(client)]), key)),
  }));
} else {
  console.error("usage: webauthn-fixture.mjs register|assert <keyfile> <origin> <code|challenge> [forge]");
  process.exit(2);
}
