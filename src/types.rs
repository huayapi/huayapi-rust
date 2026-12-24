//! Value types shared by every part of the API.

use std::{fmt, str::FromStr};

use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::Value;

/// A money amount: at most two decimal places, always a string such as `"100.00"` in JSON.
///
/// JSON numbers are rejected on the way in, as the API never sends them for money.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Amount(Decimal);

/// The value is not a decimal number with at most two decimal places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a decimal amount with at most 2 decimal places")]
pub struct InvalidAmount;

impl Amount {
    /// 0.00
    pub const ZERO: Self = Self(Decimal::ZERO);

    /// Wraps a decimal; fails instead of rounding when it has more than two decimal places.
    pub fn new(value: Decimal) -> std::result::Result<Self, InvalidAmount> {
        let value = value.normalize();
        if value.scale() > 2 {
            return Err(InvalidAmount);
        }
        Ok(Self(if value.is_zero() {
            Decimal::ZERO
        } else {
            value
        }))
    }

    /// Builds an amount from hundredths, for example satang: `10050` is `100.50`.
    pub fn from_minor(units: i64) -> Self {
        Self(Decimal::new(units, 2).normalize())
    }

    /// The amount as a decimal, for arithmetic.
    pub fn decimal(self) -> Decimal {
        self.0
    }

    /// Greater than zero.
    pub fn is_positive(self) -> bool {
        self.0 > Decimal::ZERO
    }
}

impl TryFrom<Decimal> for Amount {
    type Error = InvalidAmount;

    fn try_from(value: Decimal) -> std::result::Result<Self, InvalidAmount> {
        Self::new(value)
    }
}

impl From<Amount> for Decimal {
    fn from(value: Amount) -> Self {
        value.0
    }
}

impl FromStr for Amount {
    type Err = InvalidAmount;

    fn from_str(s: &str) -> std::result::Result<Self, InvalidAmount> {
        // Decimal also accepts "1_000", "+1" and ".5"; the API's format does not.
        let digits = s.strip_prefix('-').unwrap_or(s);
        let plain = digits.starts_with(|c: char| c.is_ascii_digit())
            && digits.ends_with(|c: char| c.is_ascii_digit())
            && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        if !plain {
            return Err(InvalidAmount);
        }
        Self::new(Decimal::from_str_exact(s).map_err(|_| InvalidAmount)?)
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}", self.0)
    }
}

impl fmt::Debug for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Amount({self})")
    }
}

impl Serialize for Amount {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Amount {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse()
            .map_err(|e| D::Error::custom(format_args!("{text:?} is {e}")))
    }
}

/// A partner secret, token or response body: `Debug` never prints it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// Wraps a secret value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret itself.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl<T: Into<String>> From<T> for Secret {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// One page of a list. Pass `next` back as the `after` (or `cursor`) of the same query.
#[derive(Debug, Clone, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Page<T> {
    /// Entries of this page.
    pub items: Vec<T>,
    /// Cursor of the next page; `None` on the last one.
    #[serde(default, deserialize_with = "opt_text")]
    pub next: Option<String>,
}

/// Reads fields whose JSON type the API reference leaves open (timestamps, round numbers,
/// cursors): strings are kept as they are, anything else becomes its JSON text.
pub(crate) fn opt_text<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Null => None,
        Value::String(s) => Some(s),
        other => Some(other.to_string()),
    })
}

/// Reads `1`/`0` as well as `true`/`false`; the lottery settings use both.
pub(crate) fn flag<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    match Value::deserialize(d)? {
        Value::Null => Ok(false),
        Value::Bool(b) => Ok(b),
        Value::Number(n) => Ok(n.as_f64() != Some(0.0)),
        other => Err(D::Error::custom(format_args!("{other} is not a flag"))),
    }
}

/// Writes a flag as `1` or `0`.
pub(crate) fn as_flag<S: Serializer>(on: &bool, s: S) -> std::result::Result<S::Ok, S::Error> {
    s.serialize_u8((*on).into())
}

/// Writes a decimal as a JSON number, which the lottery settings expect.
pub(crate) fn as_number<S: Serializer>(
    value: &Decimal,
    s: S,
) -> std::result::Result<S::Ok, S::Error> {
    use rust_decimal::prelude::ToPrimitive;

    if value.fract().is_zero()
        && let Some(integer) = value.to_i64()
    {
        return s.serialize_i64(integer);
    }
    let float = value.to_f64().filter(|f| f.is_finite());
    s.serialize_f64(float.ok_or_else(|| serde::ser::Error::custom("number out of range"))?)
}

/// Declares a string enum that keeps values this version does not know in `Other`.
macro_rules! open_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
            /// A value this version of the crate does not know.
            Other(String),
        }

        impl $name {
            /// The value as the API spells it.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $text,)+
                    Self::Other(s) => s,
                }
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                match s {
                    $($text => Self::$variant,)+
                    _ => Self::Other(s.to_owned()),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                Ok(Self::from(String::deserialize(d)?.as_str()))
            }
        }
    };
}
pub(crate) use open_enum;

open_enum! {
    /// Bet type, the `code` of a bet line. A round accepts only the codes in its `rates`.
    BetCode {
        /// 3 ตัวบน
        ThreeTop = "three_top",
        /// 3 ตัวโต๊ด
        ThreeTod = "three_tod",
        /// 3 ตัวหน้า
        ThreeTop2 = "three_top2",
        /// 3 ตัวหน้า
        ThreeFront = "three_front",
        /// 3 ตัวหน้า
        ThreeFt = "three_ft",
        /// 3 ตัวล่าง
        ThreeUnd2 = "three_und2",
        /// 3 ตัวล่าง
        ThreeUnder = "three_under",
        /// 3 ตัวหลัง
        ThreeBack = "three_back",
        /// 2 ตัวบน
        TwoTop = "two_top",
        /// 2 ตัวล่าง
        TwoUnder = "two_under",
        /// 2 ตัวหน้า
        TwoFt = "two_ft",
        /// 2 ตัวหลัง
        TwoBk = "two_bk",
        /// วิ่งบน
        RunTop = "run_top",
        /// วิ่งล่าง
        RunUnder = "run_under",
        /// 4 ตัวตรง
        FourDt = "four_dt",
        /// 4 ตัวโต๊ด
        FourTod = "four_tod",
    }
}

impl BetCode {
    /// How many digits the number of this bet type has; `None` for unknown codes.
    pub fn digits(&self) -> Option<usize> {
        Some(match self {
            Self::RunTop | Self::RunUnder => 1,
            Self::TwoTop | Self::TwoUnder | Self::TwoFt | Self::TwoBk => 2,
            Self::ThreeTop
            | Self::ThreeTod
            | Self::ThreeTop2
            | Self::ThreeFront
            | Self::ThreeFt
            | Self::ThreeUnd2
            | Self::ThreeUnder
            | Self::ThreeBack => 3,
            Self::FourDt | Self::FourTod => 4,
            Self::Other(_) => return None,
        })
    }
}

open_enum! {
    /// Kind of a market.
    MarketKind {
        /// Ordinary lottery: `/v1/bets`.
        Normal = "normal",
        /// Lottery set (หวยชุด): `/v1/sets`.
        Set = "set",
        /// Yeekee (ยี่กี); only seen in the lottery settings.
        Yeekee = "yeekee",
    }
}

open_enum! {
    /// Status of a ticket.
    TicketStatus {
        /// Bought, waiting for the result.
        Accepted = "accepted",
        /// The result is out and winnings are paid.
        Settled = "settled",
        /// Cancelled and refunded.
        Cancelled = "cancelled",
        /// The round was voided.
        Void = "void",
    }
}

open_enum! {
    /// Where a player's balance lives.
    WalletMode {
        /// Seamless wallet: on the partner's site, through the callbacks.
        Partner = "partner",
        /// Credit line: at Huay.
        Native = "native",
    }
}

open_enum! {
    /// State of a wallet transaction at Huay.
    WalletTransactionState {
        /// Not sent yet.
        Pending = "pending",
        /// The callback is in flight.
        Sending = "sending",
        /// The partner confirmed it.
        Succeeded = "succeeded",
        /// The partner rejected it.
        Failed = "failed",
        /// No clear answer from the partner; needs a recheck.
        Unknown = "unknown",
    }
}

/// Direction of a wallet transaction, seen from the player's balance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Operation {
    /// Takes the stake of a bet.
    Debit,
    /// Pays winnings.
    Credit,
    /// Returns the stake of a cancelled or voided bet.
    Refund,
}

/// Result of a round: bet code → winning numbers, e.g. `{"three_top": ["482"]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LotteryResult(pub Value);

impl LotteryResult {
    /// Winning numbers of a bet type; empty when the result has none.
    pub fn numbers(&self, code: &BetCode) -> Vec<&str> {
        self.0
            .get(code.as_str())
            .and_then(Value::as_array)
            .map(|numbers| numbers.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_are_two_decimal_strings() {
        for (input, output) in [
            ("100", "100.00"),
            ("0.5", "0.50"),
            ("1500.00", "1500.00"),
            ("1.2300", "1.23"),
            ("-3.1", "-3.10"),
            ("-0.00", "0.00"),
        ] {
            assert_eq!(input.parse::<Amount>().unwrap().to_string(), output);
        }
        assert_eq!(Amount::from_minor(10050).to_string(), "100.50");
        assert_eq!(
            serde_json::to_string(&Amount::from_minor(5)).unwrap(),
            r#""0.05""#
        );
    }

    #[test]
    fn bad_amounts_are_rejected() {
        for input in [
            "", "1.005", "1e3", "1_000", "+1", ".5", "1.", "1.2.3", " 1", "-", "abc",
        ] {
            assert_eq!(input.parse::<Amount>(), Err(InvalidAmount), "{input:?}");
        }
        assert!(serde_json::from_str::<Amount>("100").is_err());
    }

    #[test]
    fn open_enums_keep_unknown_values() {
        let code: BetCode = serde_json::from_str(r#""five_top""#).unwrap();
        assert_eq!(code, BetCode::Other("five_top".into()));
        assert_eq!(serde_json::to_string(&code).unwrap(), r#""five_top""#);
        assert_eq!(BetCode::from("two_bk"), BetCode::TwoBk);
    }

    #[test]
    fn secrets_are_not_printed() {
        assert!(!format!("{:?}", Secret::new("hunter2")).contains("hunter2"));
    }

    #[test]
    fn untyped_fields_become_text() {
        let page = |json| serde_json::from_str::<Page<u8>>(json).unwrap().next;
        assert_eq!(page(r#"{"items":[],"next":"abc"}"#), Some("abc".into()));
        assert_eq!(page(r#"{"items":[],"next":42}"#), Some("42".into()));
        assert_eq!(page(r#"{"items":[],"next":null}"#), None);
        assert_eq!(page(r#"{"items":[]}"#), None);
    }
}
