//! The expected signatures come from a separate implementation (Python's hmac and json).

use huayapi::{
    Secret, json,
    reqwest::header::{HeaderMap, HeaderValue},
    signature::{VerifyError, canonical_json, sign, verify},
};

const NOW: i64 = 1_767_225_600;
const BODY: &str =
    r#"{ "externalUserId": "player_1001", "displayName": "สมชาย \"A\"", "currency": "THB" }"#;
const SIGNATURE: &str = "2595ff1b726d63ff8a1d78e99b2f2073071a8b3ee714727a4be834da9bbc13bc";

fn secret() -> Secret {
    Secret::new("test-secret")
}

fn headers(nonce: &str, signature: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-huay-timestamp", HeaderValue::from(NOW));
    headers.insert("x-huay-nonce", nonce.parse().unwrap());
    headers.insert("x-huay-signature", signature.parse().unwrap());
    headers
}

#[test]
fn matches_known_signatures() {
    let body = serde_json::from_str(BODY).unwrap();
    assert_eq!(
        sign(&secret(), NOW, "nonce-0001", &canonical_json(&body)),
        SIGNATURE
    );
    assert_eq!(
        sign(&secret(), NOW, "nonce-0002", "{}"),
        "de7aab5b447548ac937d01314c439294d10f154fe5f8bab009524ad5f46dac83"
    );
}

#[test]
fn canonical_json_is_what_javascript_writes() {
    for (input, output) in [
        (
            r#"{"b":1,"a":{"d":[3,1,2],"c":null}}"#,
            r#"{"a":{"c":null,"d":[3,1,2]},"b":1}"#,
        ),
        (
            r#"{"a":1.0,"b":-0.0,"c":1.50,"d":1e21,"e":1e-7}"#,
            r#"{"a":1,"b":0,"c":1.5,"d":1e+21,"e":1e-7}"#,
        ),
        (
            r#"[9007199254740993,18446744073709551615]"#,
            "[9007199254740992,18446744073709552000]",
        ),
        (
            r#"["\u001f\u007f\n\/ก\u2028"]"#,
            "[\"\\u001f\u{7f}\\n/ก\u{2028}\"]",
        ),
        // U+10000 is D800 DC00 in UTF-16, so JavaScript sorts it before U+FFFF.
        (
            "{\"\u{ffff}\":1,\"\u{10000}\":2}",
            "{\"\u{10000}\":2,\"\u{ffff}\":1}",
        ),
        (r#"{"a":[],"b":{},"c":true}"#, r#"{"a":[],"b":{},"c":true}"#),
    ] {
        assert_eq!(
            canonical_json(&serde_json::from_str(input).unwrap()),
            output
        );
    }
}

#[test]
fn verifies_and_refuses() {
    let ok = headers("nonce-0001", SIGNATURE);
    let check = |headers: &HeaderMap, body: &str, now| {
        verify(&secret(), headers, body.as_bytes(), now).map(|v| v.body)
    };

    let body = check(&ok, BODY, NOW).unwrap();
    assert_eq!(body["currency"], json!("THB"));
    assert!(check(&ok, BODY, NOW + 300).is_ok());
    assert!(check(&ok, BODY, NOW - 300).is_ok());

    assert_eq!(check(&ok, BODY, NOW + 301), Err(VerifyError::Timestamp));
    assert_eq!(check(&ok, BODY, NOW - 301), Err(VerifyError::Timestamp));
    assert_eq!(check(&ok, BODY, i64::MIN), Err(VerifyError::Timestamp));
    assert_eq!(check(&ok, "{}", NOW), Err(VerifyError::Signature));
    assert_eq!(check(&ok, "not json", NOW), Err(VerifyError::Body));
    assert_eq!(
        check(&headers("nonce-0002", SIGNATURE), BODY, NOW),
        Err(VerifyError::Signature)
    );
    assert_eq!(
        check(&headers("nonce-0001", "zz"), BODY, NOW),
        Err(VerifyError::Signature)
    );
    assert_eq!(
        check(&headers("nonce-0001", &SIGNATURE[..32]), BODY, NOW),
        Err(VerifyError::Signature)
    );
    assert_eq!(
        check(&headers("short", SIGNATURE), BODY, NOW),
        Err(VerifyError::Nonce)
    );
    assert_eq!(
        check(&headers("bad nonce", SIGNATURE), BODY, NOW),
        Err(VerifyError::Nonce)
    );

    let other = Secret::new("other-secret");
    assert_eq!(
        verify(&other, &ok, BODY.as_bytes(), NOW).map(|v| v.body),
        Err(VerifyError::Signature)
    );
    let mut missing = ok.clone();
    missing.remove("x-huay-signature");
    assert_eq!(
        check(&missing, BODY, NOW),
        Err(VerifyError::Header("x-huay-signature"))
    );
}
