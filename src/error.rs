use reqwest::StatusCode;
use serde_json::Value;

use crate::types::{Secret, open_enum};

/// Result of an API call.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an API call failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The arguments or the configuration are not usable; nothing was sent.
    #[error("invalid input: {0}")]
    Invalid(String),
    /// The request did not complete: connection, TLS or timeout.
    #[error("request failed: {0}")]
    Http(#[source] reqwest::Error),
    /// The API answered with an error status.
    #[error(transparent)]
    Api(Box<ApiError>),
    /// The API answered with success, but the body was not what the reference describes.
    #[error("unexpected response body: {source}")]
    Decode {
        /// What did not match.
        #[source]
        source: serde_json::Error,
        /// The body as received. It may hold tokens, so `Debug` does not print it.
        body: Secret,
    },
}

/// An error answer of the API.
#[derive(Debug, Clone, thiserror::Error)]
#[error("API error {code} (HTTP {status}){}", .message.as_ref().map(|m| format!(": {m}")).unwrap_or_default())]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Error code; `Other("")` when the body carried none.
    pub code: ErrorCode,
    /// Human-readable message, when there is one.
    pub message: Option<String>,
    /// Id of the request at Huay, to quote when asking for support.
    pub request_id: Option<String>,
    /// The whole body: JSON, or a JSON string holding the text when it was not JSON.
    pub body: Value,
}

impl Error {
    /// The API's error code, when the API answered with one.
    pub fn code(&self) -> Option<&ErrorCode> {
        match self {
            Self::Api(e) => Some(&e.code),
            _ => None,
        }
    }

    /// The server may have carried out the request even though the call failed: it was sent
    /// but its answer was lost, unreadable, or a 5xx.
    pub fn outcome_unknown(&self) -> bool {
        match self {
            Self::Invalid(_) => false,
            Self::Http(e) => !e.is_connect() && !e.is_builder(),
            Self::Api(e) => e.status.is_server_error(),
            Self::Decode { .. } => true,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // The URL can hold a launch token.
        Self::Http(e.without_url())
    }
}

impl ApiError {
    /// Reads an error body. The API sends `{"error": CODE, "requestId": …}`; other usual
    /// places are tried too, as answers of a proxy or the lottery settings differ.
    pub(crate) fn from_body(status: StatusCode, bytes: &[u8]) -> Self {
        let body: Value = serde_json::from_slice(bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into_owned()));
        let text = |pointer: &str| body.pointer(pointer).and_then(Value::as_str);
        let code = ["/code", "/error/code", "/error"]
            .into_iter()
            .find_map(text);
        // {"error": "Not Found", "message": "ROUND_NOT_FOUND"}: the code is the shouted one.
        let shouted = |s: &&str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        };
        let message = ["/message", "/error/message"].into_iter().find_map(text);
        let code = code
            .filter(shouted)
            .or(message.filter(shouted))
            .or(code)
            .unwrap_or_default();
        Self {
            status,
            code: ErrorCode::from(code),
            message: message.filter(|m| *m != code).map(str::to_owned),
            request_id: text("/requestId").map(str::to_owned),
            body,
        }
    }
}

open_enum! {
    /// Error codes named in the API reference.
    ErrorCode {
        /// Unknown tenant.
        InvalidTenant = "INVALID_TENANT",
        /// Unknown partner, or not yours.
        PartnerNotFound = "PARTNER_NOT_FOUND",
        /// The currency differs from the wallet settings.
        CurrencyMismatch = "CURRENCY_MISMATCH",
        /// The nonce is missing or malformed.
        PartnerNonceRequired = "PARTNER_NONCE_REQUIRED",
        /// The timestamp is more than 300 seconds off; check the clock.
        PartnerSignatureExpired = "PARTNER_SIGNATURE_EXPIRED",
        /// The signature does not match; check the secret.
        PartnerSignatureInvalid = "PARTNER_SIGNATURE_INVALID",
        /// The nonce was used before.
        PartnerReplay = "PARTNER_REPLAY",
        /// The launch token is wrong, used or expired.
        PartnerLaunchInvalid = "PARTNER_LAUNCH_INVALID",
        /// The player's account is suspended or missing.
        AccountUnavailable = "ACCOUNT_UNAVAILABLE",
        /// The partner's wallet callback gave no clear answer.
        PartnerWalletUnknown = "PARTNER_WALLET_UNKNOWN",
        /// The partner's wallet callback answered something that is not valid.
        PartnerWalletInvalidResponse = "PARTNER_WALLET_INVALID_RESPONSE",
        /// The callback URL is not HTTPS.
        PartnerCallbackHttpsRequired = "PARTNER_CALLBACK_HTTPS_REQUIRED",
        /// The wallet has no secret yet and none was sent.
        PartnerSecretRequired = "PARTNER_SECRET_REQUIRED",
        /// The session is not one of this member's.
        SessionNotFound = "SESSION_NOT_FOUND",
        /// Wrong username or password.
        InvalidCredentials = "INVALID_CREDENTIALS",
        /// The login needs a second factor.
        TwoFactorRequired = "TWO_FACTOR_REQUIRED",
        /// No such member under this partner.
        MemberNotFound = "MEMBER_NOT_FOUND",
        /// Missing permission.
        Forbidden = "FORBIDDEN",
        /// No such account in the partner's line.
        AccountNotFound = "ACCOUNT_NOT_FOUND",
        /// Not enough balance.
        InsufficientBalance = "INSUFFICIENT_BALANCE",
        /// Credit calls do not work on seamless accounts.
        PartnerWalletAccount = "PARTNER_WALLET_ACCOUNT",
        /// The partner has no account to move credit from.
        PartnerAccountRequired = "PARTNER_ACCOUNT_REQUIRED",
        /// More or less than one record lookup mode.
        RecordQueryInvalid = "RECORD_QUERY_INVALID",
        /// The date range is too long or reversed.
        RecordRangeInvalid = "RECORD_RANGE_INVALID",
        /// The cursor is not usable.
        InvalidCursor = "INVALID_CURSOR",
        /// No such record.
        RecordNotFound = "RECORD_NOT_FOUND",
        /// The access token is missing, wrong or expired.
        Unauthorized = "UNAUTHORIZED",
        /// The agent is disabled.
        AgentDisabled = "AGENT_DISABLED",
        /// A field is missing or malformed.
        ValidationError = "VALIDATION_ERROR",
        /// No such round.
        RoundNotFound = "ROUND_NOT_FOUND",
        /// The market is closed for this agent.
        MarketDisabled = "MARKET_DISABLED",
        /// The round no longer takes bets or cancellations.
        RoundClosed = "ROUND_CLOSED",
        /// The number does not fit the bet type.
        InvalidNumber = "INVALID_NUMBER",
        /// Rates changed since the quote; quote again.
        PriceChanged = "PRICE_CHANGED",
        /// No such ticket.
        TicketNotFound = "TICKET_NOT_FOUND",
        /// The ticket can no longer be cancelled.
        CancellationNotAllowed = "CANCELLATION_NOT_ALLOWED",
    }
}

impl ErrorCode {
    /// One of the `PARTNER_SIGNATURE_*` codes: wrong secret, clock or signature.
    pub fn is_signature(&self) -> bool {
        self.as_str().starts_with("PARTNER_SIGNATURE_")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(body: &str) -> ApiError {
        ApiError::from_body(StatusCode::BAD_REQUEST, body.as_bytes())
    }

    #[test]
    fn finds_the_code_in_common_shapes() {
        for body in [
            r#"{"code":"ROUND_CLOSED"}"#,
            r#"{"error":"ROUND_CLOSED"}"#,
            r#"{"error":"ROUND_CLOSED","requestId":"req-1"}"#,
            r#"{"error":{"code":"ROUND_CLOSED","message":"closed"}}"#,
            r#"{"statusCode":400,"error":"Bad Request","message":"ROUND_CLOSED"}"#,
        ] {
            assert_eq!(parse(body).code, ErrorCode::RoundClosed, "{body}");
        }
        let e = parse(r#"{"error":{"code":"ROUND_CLOSED","message":"closed"}}"#);
        assert_eq!(e.message.as_deref(), Some("closed"));
        assert!(
            parse(r#"{"code":"PARTNER_SIGNATURE_INVALID"}"#)
                .code
                .is_signature()
        );
    }

    #[test]
    fn survives_bodies_that_are_not_json() {
        let e = parse("<html>bad gateway</html>");
        assert_eq!(e.code, ErrorCode::Other(String::new()));
        assert_eq!(e.body, Value::String("<html>bad gateway</html>".into()));
    }
}
