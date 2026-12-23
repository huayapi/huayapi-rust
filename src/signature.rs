//! The HMAC signature used by partner requests and by wallet callbacks.
//!
//! ```text
//! canonical = JSON with sorted keys and no whitespace
//! bodyHash  = hex(SHA256(canonical))
//! signature = hex(HMAC_SHA256(secret, "{timestamp}.{nonce}.{bodyHash}"))
//! ```

use hmac::{Hmac, KeyInit, Mac};
use reqwest::header::HeaderMap;
use serde_json::{Number, Value};
use sha2::{Digest, Sha256};

use crate::types::Secret;

/// Tenant header, on requests to Huay only.
pub const HEADER_TENANT: &str = "x-huay-tenant";
/// Unix time in seconds.
pub const HEADER_TIMESTAMP: &str = "x-huay-timestamp";
/// One-time value of 8–100 characters `a-zA-Z0-9_.:-`.
pub const HEADER_NONCE: &str = "x-huay-nonce";
/// Lowercase hex HMAC-SHA256.
pub const HEADER_SIGNATURE: &str = "x-huay-signature";

/// How far a timestamp may be from the current time, in seconds.
pub const MAX_CLOCK_SKEW: i64 = 300;

/// Serializes JSON the way the signature needs it: object keys sorted at every level, arrays
/// in order, no whitespace, numbers and key order as JavaScript has them.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            // JavaScript sorts by UTF-16 code units, which is not UTF-8 order beyond the BMP.
            entries.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            out.push('{');
            for (i, (key, value)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(value, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::String(s) => write_string(s, out),
        Value::Number(n) => write_number(n, out),
        Value::Bool(_) | Value::Null => out.push_str(&value.to_string()),
    }
}

fn write_string(s: &str, out: &mut String) {
    // serde_json escapes the same characters, in the same form, as JSON.stringify.
    out.push_str(&Value::from(s).to_string());
}

fn write_number(n: &Number, out: &mut String) {
    const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;
    match n.as_i64() {
        Some(i) if (-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&i) => {
            out.push_str(&i.to_string());
        }
        // JavaScript holds everything else as a double: 1.0 prints as 1, 1e21 as 1e+21.
        _ => match n.as_f64() {
            Some(f) => out.push_str(ryu_js::Buffer::new().format(f)),
            None => out.push_str(&n.to_string()),
        },
    }
}

fn mac(secret: &Secret, timestamp: i64, nonce: &str, canonical: &str) -> Hmac<Sha256> {
    let body_hash = hex::encode(Sha256::digest(canonical.as_bytes()));
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.expose().as_bytes())
        .expect("HMAC accepts keys of any length");
    mac.update(format!("{timestamp}.{nonce}.{body_hash}").as_bytes());
    mac
}

/// Signs a body that is already in canonical form (see [`canonical_json`]).
pub fn sign(secret: &Secret, timestamp: i64, nonce: &str, canonical: &str) -> String {
    hex::encode(
        mac(secret, timestamp, nonce, canonical)
            .finalize()
            .into_bytes(),
    )
}

/// Why a signed request was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VerifyError {
    /// A signature header is missing or not text.
    #[error("missing or unreadable header {0}")]
    Header(&'static str),
    /// The timestamp is not a number or is too far from the current time.
    #[error("timestamp is outside the allowed window")]
    Timestamp,
    /// The nonce has a wrong length or characters.
    #[error("malformed nonce")]
    Nonce,
    /// The body is not JSON.
    #[error("body is not JSON")]
    Body,
    /// The signature does not match the body and secret.
    #[error("signature mismatch")]
    Signature,
}

/// A request whose signature is right. The nonce still has to be checked for reuse.
#[derive(Debug, Clone, PartialEq)]
pub struct Verified {
    /// The parsed body.
    pub body: Value,
    /// The request's one-time value.
    pub nonce: String,
    /// When the request was signed, in Unix seconds.
    pub timestamp: i64,
}

/// Checks timestamp, nonce format and signature of a request signed with `secret`.
///
/// `now` is the current Unix time in seconds. This does **not** detect replays: remember
/// each nonce until `timestamp + MAX_CLOCK_SKEW` and refuse it the second time, as
/// [`crate::callback::CallbackService`] does.
pub fn verify(
    secret: &Secret,
    headers: &HeaderMap,
    body: &[u8],
    now: i64,
) -> Result<Verified, VerifyError> {
    let header = |name: &'static str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .ok_or(VerifyError::Header(name))
    };
    let timestamp: i64 = header(HEADER_TIMESTAMP)?
        .parse()
        .map_err(|_| VerifyError::Timestamp)?;
    let nonce = header(HEADER_NONCE)?;
    let signature = header(HEADER_SIGNATURE)?;

    if now.abs_diff(timestamp) > MAX_CLOCK_SKEW as u64 {
        return Err(VerifyError::Timestamp);
    }
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"_.:-".contains(&b);
    if !(8..=100).contains(&nonce.len()) || !nonce.bytes().all(allowed) {
        return Err(VerifyError::Nonce);
    }
    let body: Value = serde_json::from_slice(body).map_err(|_| VerifyError::Body)?;
    let signature = hex::decode(signature).map_err(|_| VerifyError::Signature)?;
    // Compares in constant time.
    mac(secret, timestamp, nonce, &canonical_json(&body))
        .verify_slice(&signature)
        .map_err(|_| VerifyError::Signature)?;
    Ok(Verified {
        body,
        nonce: nonce.to_owned(),
        timestamp,
    })
}

/// Current Unix time in seconds.
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
