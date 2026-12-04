//! Кросс-языковая совместимость: те же фикстуры читает
//! `packages/protocol/src/conformance.test.ts`.

use eco_protocol::{codec, hash::content_hash, pairing::pairing_code, ClipboardMime, ErrorCode};
use serde_json::Value;

const VALID: &str = include_str!("../../../fixtures/protocol/valid-messages.json");
const INVALID: &str = include_str!("../../../fixtures/protocol/invalid-messages.json");
const HASHES: &str = include_str!("../../../fixtures/protocol/hash-vectors.json");
const PAIRING: &str = include_str!("../../../fixtures/protocol/pairing-vectors.json");

#[test]
fn valid_messages_decode_and_roundtrip_losslessly() {
    let messages: Vec<Value> = serde_json::from_str(VALID).unwrap();
    assert!(messages.len() >= 16);

    for original in messages {
        let msg = codec::decode(&original.to_string())
            .unwrap_or_else(|e| panic!("{e}\n{original:#}"));
        // Повторная сериализация даёт ту же JSON-структуру: ни одно поле
        // не потеряно, не переименовано и не добавлено.
        let reencoded: Value = serde_json::from_str(&codec::encode(&msg)).unwrap();
        assert_eq!(reencoded, original, "roundtrip mismatch for {}", msg.type_name());
    }
}

#[test]
fn invalid_messages_are_rejected_with_expected_code() {
    let cases: Vec<Value> = serde_json::from_str(INVALID).unwrap();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let expected = match case["code"].as_str().unwrap() {
            "bad_message" => ErrorCode::BadMessage,
            "unsupported_type" => ErrorCode::UnsupportedType,
            other => panic!("unknown code {other}"),
        };
        match codec::decode(case["raw"].as_str().unwrap()) {
            Ok(_) => panic!("case {name:?} must be rejected"),
            Err(e) => assert_eq!(e.code, expected, "case {name:?}: {}", e.message),
        }
    }
}

#[test]
fn hash_vectors() {
    let vectors: Vec<Value> = serde_json::from_str(HASHES).unwrap();
    for v in vectors {
        let reps: Vec<(ClipboardMime, Vec<u8>)> = v["representations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let mime = serde_json::from_value(r["mime"].clone()).unwrap();
                (mime, hex(r["hex"].as_str().unwrap()))
            })
            .collect();
        let got = content_hash(reps.iter().map(|(m, b)| (*m, b.as_slice())));
        assert_eq!(got.as_str(), v["contentHash"].as_str().unwrap(), "{}", v["name"]);
    }
}

#[test]
fn pairing_vectors() {
    let vectors: Vec<Value> = serde_json::from_str(PAIRING).unwrap();
    for v in vectors {
        let h = hex(v["handshakeHash"].as_str().unwrap());
        assert_eq!(pairing_code(&h), v["code"].as_str().unwrap());
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn filename_vectors() {
    let vectors: Vec<Value> =
        serde_json::from_str(include_str!("../../../fixtures/protocol/filename-vectors.json")).unwrap();
    for v in vectors {
        let input = v["input"].as_str().unwrap();
        assert_eq!(
            eco_protocol::filename::sanitize_file_name(input),
            v["output"].as_str().unwrap(),
            "input {input:?}"
        );
    }
}
