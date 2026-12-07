//! A web device's passkey, checked by wsxd itself (docs/secrets.md "Web"): an ES256 key made
//! with user verification, and each reveal or Save signed over a one-use challenge. The web
//! server relays a confirm but cannot make one.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use wsx_core::secret::{Assertion, Passkey, Registration};

/// The SubjectPublicKeyInfo of a P-256 key without its point: `getPublicKey()` gives this and
/// the 65-byte uncompressed point after it.
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
const FLAG_USER_PRESENT: u8 = 0x01;
const FLAG_USER_VERIFIED: u8 = 0x04;

pub(crate) fn decode(field: &str, text: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .map_err(|_| format!("{field} is not base64url"))
}

pub(crate) fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The host of `origin` (`https://host[:port]`): the relying party a passkey is made for.
pub(crate) fn rp_id(origin: &str) -> Option<String> {
    let rest = origin.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[derive(serde::Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
}

fn client_data(text: &str) -> Result<ClientData, String> {
    serde_json::from_slice(&decode("clientDataJSON", text)?)
        .map_err(|_| "clientDataJSON is not WebAuthn client data".into())
}

/// The challenge an assertion signed, to find what it confirms.
pub(crate) fn challenge_of(assertion: &Assertion) -> Option<String> {
    client_data(&assertion.client_data_json)
        .ok()
        .map(|data| data.challenge)
}

/// The flags and counter of authenticator data made for `rp_id`, with a person present and
/// verified (Face ID, Touch ID, a PIN).
fn authenticator(data: &[u8], rp_id: &str) -> Result<u32, String> {
    if data.len() < 37 {
        return Err("authenticator data is too short".into());
    }
    if data[..32] != Sha256::digest(rp_id.as_bytes())[..] {
        return Err(format!("the passkey is not for {rp_id}"));
    }
    let flags = data[32];
    if flags & FLAG_USER_PRESENT == 0 || flags & FLAG_USER_VERIFIED == 0 {
        return Err("the device did not verify its user".into());
    }
    Ok(u32::from_be_bytes([data[33], data[34], data[35], data[36]]))
}

/// A new passkey for `device` on `origin`, made over `challenge` (base64url).
pub(crate) fn register(
    registration: &Registration,
    challenge: &str,
    origin: &str,
) -> Result<(String, u32), String> {
    let rp_id = rp_id(origin).ok_or("the site has no host")?;
    let data = client_data(&registration.client_data_json)?;
    if data.kind != "webauthn.create" || data.challenge != challenge {
        return Err("the registration does not answer this code".into());
    }
    if data.origin != origin {
        return Err(format!(
            "the registration is from {}, not {origin}",
            data.origin
        ));
    }
    let counter = authenticator(
        &decode("authenticatorData", &registration.authenticator_data)?,
        &rp_id,
    )?;
    let spki = decode("publicKey", &registration.public_key)?;
    let point = spki
        .strip_prefix(&P256_SPKI_PREFIX[..])
        .filter(|point| point.len() == 65)
        .ok_or("the passkey is not an ES256 (P-256) key")?;
    VerifyingKey::from_sec1_bytes(point).map_err(|_| "the passkey's point is not on P-256")?;
    if decode("credential id", &registration.credential_id)?.is_empty() {
        return Err("the credential id is empty".into());
    }
    Ok((encode(point), counter))
}

/// Check `assertion` against `passkey` over `challenge`; the counter to keep after it.
pub(crate) fn verify(
    passkey: &Passkey,
    assertion: &Assertion,
    challenge: &str,
) -> Result<u32, String> {
    if assertion.credential_id != passkey.credential_id {
        return Err("the assertion is from another passkey".into());
    }
    let data = client_data(&assertion.client_data_json)?;
    if data.kind != "webauthn.get" || data.challenge != challenge {
        return Err("the assertion does not answer this challenge".into());
    }
    if data.origin != passkey.origin {
        return Err(format!(
            "the assertion is from {}, not {}",
            data.origin, passkey.origin
        ));
    }
    let authenticator_data = decode("authenticatorData", &assertion.authenticator_data)?;
    let counter = authenticator(&authenticator_data, &passkey.rp_id)?;
    // ^ An authenticator that keeps no counter sends 0 each time; one that does must go up.
    if (counter != 0 || passkey.counter != 0) && counter <= passkey.counter {
        return Err("the passkey's counter went back: a copied key".into());
    }
    let key = VerifyingKey::from_sec1_bytes(&decode("public key", &passkey.public_key)?)
        .map_err(|_| "the stored passkey is not a P-256 key")?;
    let signature = Signature::from_der(&decode("signature", &assertion.signature)?)
        .map_err(|_| "the signature is not DER ECDSA")?;
    let mut signed = authenticator_data;
    signed.extend_from_slice(&Sha256::digest(decode(
        "clientDataJSON",
        &assertion.client_data_json,
    )?));
    key.verify(&signed, &signature)
        .map_err(|_| "the signature does not hold")?;
    Ok(counter)
}
