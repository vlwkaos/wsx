use super::*;
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use sha2::{Digest, Sha256};
use wsx_core::secret::{Change, Registration};

const ORIGIN: &str = "http://localhost:4700";
const VALUE: &str = "ghp_protocol_value_8c1f2e";

/// A software ES256 authenticator, as a phone's passkey answers.
struct Key {
    signing: SigningKey,
    credential: String,
    counter: u32,
}

impl Key {
    fn new(seed: u8) -> Self {
        Self {
            signing: SigningKey::from_bytes(&[seed; 32].into()).unwrap(),
            credential: passkey::encode(&[seed; 16]),
            counter: 0,
        }
    }

    fn data(&mut self) -> Vec<u8> {
        self.counter += 1;
        let mut data = Sha256::digest(b"localhost").to_vec();
        data.push(0x05);
        data.extend(self.counter.to_be_bytes());
        data
    }

    fn client(kind: &str, challenge: &str) -> String {
        passkey::encode(
            serde_json::json!({ "type": kind, "challenge": challenge, "origin": ORIGIN })
                .to_string()
                .as_bytes(),
        )
    }

    fn registration(&mut self, code: &str) -> Registration {
        let mut spki = vec![
            0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
            0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
        ];
        spki.extend(
            self.signing
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes(),
        );
        Registration {
            credential_id: self.credential.clone(),
            client_data_json: Self::client("webauthn.create", &passkey::encode(code.as_bytes())),
            authenticator_data: passkey::encode(&self.data()),
            public_key: passkey::encode(&spki),
        }
    }

    fn assertion(&mut self, challenge: &str) -> Assertion {
        let data = self.data();
        let client = Self::client("webauthn.get", challenge);
        let mut signed = data.clone();
        signed.extend(Sha256::digest(passkey::decode("client", &client).unwrap()));
        let signature: Signature = self.signing.sign(&signed);
        Assertion {
            credential_id: self.credential.clone(),
            client_data_json: client,
            authenticator_data: passkey::encode(&data),
            signature: passkey::encode(signature.to_der().as_bytes()),
        }
    }
}

fn device() -> Device {
    Device {
        id: "phone".into(),
        name: "iPhone".into(),
        origin: ORIGIN.into(),
    }
}

fn owner() {
    Peer {
        pid: 1,
        sandboxed: false,
        agent: false,
        actor: None,
        sandbox: None,
    }
    .enter();
}

fn challenge(purpose: Purpose) -> String {
    match handle(Action::Challenge {
        device: device(),
        purpose,
    }) {
        Response::Challenge { challenge, .. } => challenge,
        other => panic!("{other:?}"),
    }
}

/// docs/secrets.md "Proof", row "No command prints a value": of every request that answers
/// about a secret, only a reveal with a valid assertion carries the value, in its JSON or its
/// `{:?}`; a reused challenge, a forged assertion and a sandboxed peer get none.
#[test]
fn only_a_confirmed_reveal_carries_a_value() {
    owner();
    let reveal = Purpose::Reveal {
        list: GLOBAL.into(),
        name: "GITHUB_TOKEN".into(),
    };
    let reveal_action = |assertion| Action::Reveal {
        list: GLOBAL.into(),
        name: "GITHUB_TOKEN".into(),
        copy: false,
        device: device(),
        assertion,
    };
    let mut answers = Vec::new();
    answers.push(handle(Action::Set {
        list: GLOBAL.into(),
        changes: vec![Change {
            name: "GITHUB_TOKEN".into(),
            value: Some(VALUE.to_string().into()),
            remove: false,
        }],
        sessions: None,
        device: None,
        assertion: None,
    }));
    let code = match handle(Action::PasskeyCode) {
        Response::Code { code, .. } => code,
        other => panic!("{other:?}"),
    };
    let mut key = Key::new(7);
    answers.push(handle(Action::PasskeyRegister {
        code: code.clone(),
        device: device(),
        registration: key.registration(&code),
    }));
    assert!(
        matches!(answers.last(), Some(Response::Done)),
        "{answers:?}"
    );
    answers.push(handle(Action::List { log: true }));
    answers.push(handle(reveal_action(None)));
    // ^ Signed by a key the device never registered.
    let forged = challenge(reveal.clone());
    answers.push(handle(reveal_action(Some(Key::new(9).assertion(&forged)))));
    let used = challenge(reveal.clone());
    let first = key.assertion(&used);
    answers.push(handle(reveal_action(Some(first.clone()))));
    let shown = answers.pop().unwrap();
    answers.push(handle(reveal_action(Some(first))));
    // ^ A Save's challenge confirms no reveal.
    let other = challenge(Purpose::Save { digest: "0".into() });
    answers.push(handle(reveal_action(Some(key.assertion(&other)))));
    // ^ A sandboxed peer gets no challenge, so it voids none of the owner's.
    let pending = challenge(reveal.clone());
    Peer {
        pid: 2,
        sandboxed: true,
        agent: false,
        actor: None,
        sandbox: None,
    }
    .enter();
    answers.push(handle(Action::Challenge {
        device: device(),
        purpose: reveal.clone(),
    }));
    answers.push(handle(reveal_action(Some(key.assertion(&pending)))));
    answers.push(handle(Action::Set {
        list: GLOBAL.into(),
        changes: vec![Change {
            name: "GITHUB_TOKEN".into(),
            value: None,
            remove: true,
        }],
        sessions: None,
        device: None,
        assertion: None,
    }));
    owner();
    let after = handle(reveal_action(Some(key.assertion(&pending))));
    assert!(matches!(after, Response::Value { .. }), "{after:?}");
    answers.push(handle(Action::List { log: true }));

    let Response::Value { value, .. } = &shown else {
        panic!("a confirmed reveal answered {shown:?}");
    };
    assert_eq!(&**value, VALUE);
    assert!(!format!("{shown:?}").contains(VALUE));
    assert!(serde_json::to_string(&shown).unwrap().contains(VALUE));
    for answer in &answers {
        let json = serde_json::to_string(answer).unwrap();
        assert!(!json.contains(VALUE), "{json}");
        assert!(!format!("{answer:?}").contains(VALUE));
    }
    let kinds: Vec<_> = answers
        .iter()
        .filter_map(|answer| match answer {
            Response::Error(error) => Some(error.kind),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ErrorKind::ConfirmRequired,
            ErrorKind::ConfirmFailed,
            ErrorKind::ConfirmFailed,
            ErrorKind::ConfirmFailed,
            ErrorKind::Refused,
            ErrorKind::Refused,
            ErrorKind::Refused,
        ]
    );
    let Some(Response::Lists { audit, .. }) = answers.last() else {
        panic!("{answers:?}");
    };
    let actions: Vec<_> = audit
        .iter()
        .map(|line| (line.action, line.by.as_str()))
        .collect();
    assert!(
        actions.contains(&(AuditAction::Show, "web:iPhone")),
        "{actions:?}"
    );
    assert!(
        actions.contains(&(AuditAction::Refused, "sandboxed pid 2")),
        "{actions:?}"
    );
}
