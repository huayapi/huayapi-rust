//! The player's side, for sites that build their own UI: lobby, rounds, bets and tickets.

use std::fmt;

use reqwest::{Method, RequestBuilder};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::{
    client::{HuayClient, Query, json_body},
    error::{Error, Result},
    types::{
        Amount, BetCode, LotteryResult, MarketKind, Page, Secret, TicketStatus, WalletMode,
        opt_text,
    },
};

/// Header that makes repeated bets and cancellations harmless.
const IDEMPOTENCY_KEY: &str = "idempotency-key";

/// Calls with a player's access token. Made by [`HuayClient::member`].
#[derive(Debug, Clone)]
pub struct Member {
    client: HuayClient,
    token: Secret,
}

/// A player session, traded for a launch token.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// Bearer token for [`HuayClient::member`].
    pub access_token: Secret,
    /// For [`HuayClient::refresh_token`].
    pub refresh_token: Secret,
    /// Seconds until the access token expires, usually 900.
    pub expires_in: u64,
    /// The player's balance.
    pub balance: Amount,
    /// The partner the player belongs to.
    pub partner_id: String,
}

/// Renewed tokens. The reference does not describe this answer; everything except the access
/// token is therefore optional.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenPair {
    /// New Bearer token.
    pub access_token: Secret,
    /// New refresh token; keep the old one when absent.
    pub refresh_token: Option<Secret>,
    /// Seconds until the access token expires.
    pub expires_in: Option<u64>,
}

/// A market (ห้องหวย) in the lobby.
#[derive(Debug, Clone, Deserialize)]
pub struct Market {
    /// Market id.
    pub id: String,
    /// Name to show.
    pub title: String,
    /// Ordinary lottery or set.
    pub kind: MarketKind,
    /// Settings such as `category`, `imageUrl` and `cancel`.
    pub config: Option<Value>,
}

/// A round as the public endpoints show it.
#[derive(Debug, Clone, Deserialize)]
pub struct PublicRound {
    /// Round id.
    pub id: String,
    /// Market id.
    pub market_id: String,
    /// Number of the round within its day.
    #[serde(default, deserialize_with = "opt_text")]
    pub round_no: Option<String>,
    /// Business date; only with the latest result.
    #[serde(default, deserialize_with = "opt_text")]
    pub session_date: Option<String>,
    /// When betting opens, as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub opens_at: Option<String>,
    /// When betting closes, as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub closes_at: Option<String>,
    /// Round status.
    pub status: String,
    /// Winning numbers once drawn.
    pub result: Option<LotteryResult>,
}

/// A round with its rates, for the betting page.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    /// Round id.
    pub id: String,
    /// Market id.
    pub market_id: String,
    /// Name to show.
    pub title: Option<String>,
    /// Ordinary lottery or set.
    pub kind: MarketKind,
    /// When betting opens, as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub opens_at: Option<String>,
    /// When betting closes, as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub closes_at: Option<String>,
    /// When number shooting (ยิงเลข) closes, as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub shoot_closes_at: Option<String>,
    /// Round status.
    pub status: String,
    /// Winning numbers once drawn.
    pub result: Option<LotteryResult>,
    /// Rules such as `cancel` and, for sets, `setRewards`.
    pub config: Option<Value>,
    /// The bet types this round takes.
    #[serde(default)]
    pub rates: Vec<Rate>,
}

/// A bet type a round takes.
#[derive(Debug, Clone, Deserialize)]
pub struct Rate {
    /// Bet type.
    pub code: BetCode,
    /// Payout and limits.
    pub config: RateConfig,
}

/// Payout and limits of a bet type.
#[derive(Debug, Clone, Deserialize)]
pub struct RateConfig {
    /// Payout per unit bet.
    pub rate: Option<Decimal>,
    /// Smallest bet.
    pub min: Option<Decimal>,
    /// Largest bet.
    pub max: Option<Decimal>,
    /// Fields the reference does not name.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One bet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BetLine {
    code: BetCode,
    number: String,
    amount: Amount,
}

impl BetLine {
    /// Checks that the number has the digits its bet type needs and the amount is positive.
    pub fn new(code: BetCode, number: impl Into<String>, amount: Amount) -> Result<Self> {
        let number = number.into();
        let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        if !digits || code.digits().is_some_and(|n| n != number.len()) {
            return Err(Error::Invalid(format!("number {number:?} for {code}")));
        }
        if !amount.is_positive() {
            return Err(Error::Invalid("bet amount must be positive".into()));
        }
        Ok(Self {
            code,
            number,
            amount,
        })
    }
}

/// Bets to price, 1–200 lines.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteRequest {
    /// The round to bet on.
    pub round_id: String,
    /// The bets.
    pub lines: Vec<BetLine>,
}

impl QuoteRequest {
    /// Bets on a round.
    pub fn new(round_id: impl Into<String>, lines: Vec<BetLine>) -> Self {
        Self {
            round_id: round_id.into(),
            lines,
        }
    }

    /// Turns the priced bets into a ticket to buy at exactly the quoted price.
    pub fn accept(self, quote: &Quote) -> PlaceBetRequest {
        PlaceBetRequest {
            round_id: self.round_id,
            lines: self.lines,
            quote_hash: quote.quote_hash.clone(),
            remark: None,
            template: None,
        }
    }
}

/// Price of a set of bets.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    /// Proof of the price; goes into the bet.
    pub quote_hash: String,
    /// Total bet.
    pub stake: Amount,
    /// Total to be taken from the balance.
    pub debit: Amount,
    /// Price of each line.
    pub lines: Vec<QuoteLine>,
}

/// Price of one bet.
#[derive(Debug, Clone, Deserialize)]
pub struct QuoteLine {
    /// Bet type.
    pub code: BetCode,
    /// The number bet on.
    pub number: String,
    /// Amount bet.
    pub stake: Amount,
    /// Amount to be taken from the balance.
    pub debit: Amount,
    /// Payout rate.
    pub rate: Decimal,
}

/// A ticket to buy; see [`QuoteRequest::accept`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceBetRequest {
    /// The round to bet on.
    pub round_id: String,
    /// The same lines as quoted.
    pub lines: Vec<BetLine>,
    /// From the quote.
    pub quote_hash: String,
    /// The player's note, up to 200 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    /// Id of a bet template.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

/// A ticket that was bought.
#[derive(Debug, Clone, Deserialize)]
pub struct PlacedBet {
    /// Ticket id.
    pub id: String,
    /// Ticket status.
    pub status: TicketStatus,
    /// The player's balance afterwards.
    pub balance: Amount,
    /// Total bet.
    pub stake: Option<Amount>,
    /// Total taken from the balance.
    pub debit: Option<Amount>,
}

/// One number of a lottery set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetLine {
    number: String,
    units: u32,
}

impl SetLine {
    /// `number` has four digits, `units` is at least one.
    pub fn new(number: impl Into<String>, units: u32) -> Result<Self> {
        let number = number.into();
        if number.len() != 4 || !number.bytes().all(|b| b.is_ascii_digit()) || units == 0 {
            return Err(Error::Invalid(format!("set {number:?} × {units}")));
        }
        Ok(Self { number, units })
    }
}

/// Filter of [`Member::tickets`].
#[derive(Debug, Clone, Default)]
pub struct TicketsQuery {
    /// Only this round.
    pub round_id: Option<String>,
    /// Only this status.
    pub status: Option<TicketStatus>,
    /// Page size, 1–100.
    pub limit: Option<u32>,
    /// `next` of the previous page.
    pub after: Option<String>,
}

/// A ticket without its lines.
#[derive(Debug, Clone, Deserialize)]
pub struct Ticket {
    /// Ticket id.
    pub id: String,
    /// The round bet on.
    pub round_id: String,
    /// Ticket status.
    pub status: TicketStatus,
    /// Ordinary lottery or set.
    pub kind: Option<MarketKind>,
    /// Total bet.
    pub stake: Amount,
    /// Total taken from the balance.
    pub debit: Amount,
    /// Total winnings.
    pub payout: Option<Amount>,
    /// The player's note.
    pub remark: Option<String>,
    /// Betting time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
    /// Settlement time as the API sent it.
    #[serde(default, deserialize_with = "opt_text")]
    pub settled_at: Option<String>,
}

/// A ticket with its lines.
#[derive(Debug, Clone, Deserialize)]
pub struct TicketDetail {
    /// The ticket itself.
    #[serde(flatten)]
    pub ticket: Ticket,
    /// The bets.
    pub lines: Vec<TicketLine>,
}

/// One bet of a ticket.
#[derive(Debug, Clone, Deserialize)]
pub struct TicketLine {
    /// Position on the ticket.
    pub line_no: u32,
    /// Bet type.
    pub code: BetCode,
    /// The number bet on.
    pub number: String,
    /// Amount bet.
    pub stake: Amount,
    /// Amount taken from the balance.
    pub debit: Amount,
    /// Payout rate.
    pub rate: Option<Decimal>,
    /// Number of units, for sets.
    pub units: Option<u64>,
    /// Whether it won. The reference mentions it only in sample code, so it may be missing;
    /// [`crate::partner::Partner::record_by_ticket`] always has it.
    pub won: Option<bool>,
    /// Winnings; may be missing like `won`.
    pub payout: Option<Amount>,
}

/// A cancelled ticket.
#[derive(Debug, Clone, Deserialize)]
pub struct CancelledTicket {
    /// Ticket id.
    pub id: String,
    /// [`TicketStatus::Cancelled`].
    pub status: TicketStatus,
    /// The player's balance afterwards.
    pub balance: Amount,
}

/// The signed-in player.
#[derive(Debug, Clone, Deserialize)]
pub struct Me {
    /// Account id.
    pub id: String,
    /// Username.
    pub username: String,
    /// Role.
    pub role: String,
    /// Name to show.
    pub display_name: Option<String>,
    /// Current balance.
    pub balance: Amount,
    /// Where the balance lives. The only camelCase field of this answer.
    #[serde(rename = "walletMode")]
    pub wallet_mode: WalletMode,
}

/// Makes one purchase or cancellation happen at most once. Create one per action, and use
/// the same one again when repeating that action after a lost answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    /// A new random key.
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    /// The key as text, for storing it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdempotencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<T: Into<String>> From<T> for IdempotencyKey {
    fn from(key: T) -> Self {
        Self(key.into())
    }
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

impl Member {
    pub(crate) fn new(client: HuayClient, token: Secret) -> Self {
        Self { client, token }
    }

    fn request(&self, method: Method, path: &[&str], query: Query) -> Result<RequestBuilder> {
        let mut segments = vec!["v1"];
        segments.extend(path);
        let url = self.client.url(&segments, query)?;
        Ok(self.client.bearer(&self.token, method, url))
    }

    async fn get<T: DeserializeOwned>(&self, path: &[&str], query: Query) -> Result<T> {
        let request = self.request(Method::GET, path, query)?;
        self.client.fetch(request).await
    }

    /// `GET /v1/markets`: the lobby.
    pub async fn markets(&self) -> Result<Vec<Market>> {
        Ok(self
            .get::<Items<Market>>(&["markets"], Query::new())
            .await?
            .items)
    }

    /// `GET /v1/rounds/{id}`: a round with the bet types and rates it takes.
    pub async fn round(&self, round_id: &str) -> Result<Round> {
        self.get(&["rounds", round_id], Query::new()).await
    }

    /// `POST /v1/bets/quote`: prices bets without buying.
    pub async fn quote(&self, request: &QuoteRequest) -> Result<Quote> {
        check_lines(request.lines.len())?;
        let http = self.request(Method::POST, &["bets", "quote"], Query::new())?;
        self.client.fetch(json_body(http, request)?).await
    }

    /// `POST /v1/bets`: buys a quoted ticket.
    pub async fn place_bet(
        &self,
        key: &IdempotencyKey,
        request: &PlaceBetRequest,
    ) -> Result<PlacedBet> {
        check_lines(request.lines.len())?;
        let http = self
            .request(Method::POST, &["bets"], Query::new())?
            .header(IDEMPOTENCY_KEY, key.as_str());
        self.client.fetch(json_body(http, request)?).await
    }

    /// `POST /v1/sets/quote`: prices lottery sets.
    ///
    /// The reference describes only the lines, so the answer is plain JSON, and `roundId` is
    /// sent as it is for ordinary bets.
    pub async fn quote_set(&self, round_id: &str, lines: &[SetLine]) -> Result<Value> {
        check_lines(lines.len())?;
        let http = self.request(Method::POST, &["sets", "quote"], Query::new())?;
        let body = serde_json::json!({ "roundId": round_id, "lines": lines });
        self.client.fetch(json_body(http, &body)?).await
    }

    /// `POST /v1/sets/buy`: buys lottery sets.
    ///
    /// The reference does not describe the fields, so both sides are plain JSON.
    pub async fn buy_set(&self, key: &IdempotencyKey, body: &impl Serialize) -> Result<Value> {
        let http = self
            .request(Method::POST, &["sets", "buy"], Query::new())?
            .header(IDEMPOTENCY_KEY, key.as_str());
        self.client.fetch(json_body(http, body)?).await
    }

    /// `GET /v1/tickets`: one page of the player's tickets.
    pub async fn tickets(&self, query: &TicketsQuery) -> Result<Page<Ticket>> {
        let params = Query::new()
            .maybe("roundId", query.round_id.as_ref())
            .maybe("status", query.status.as_ref())
            .maybe("limit", query.limit)
            .maybe("after", query.after.as_ref());
        self.get(&["tickets"], params).await
    }

    /// `GET /v1/tickets/{id}`: a ticket with its lines.
    pub async fn ticket(&self, ticket_id: &str) -> Result<TicketDetail> {
        self.get(&["tickets", ticket_id], Query::new()).await
    }

    /// `POST /v1/tickets/{id}/cancel`: cancels a ticket and refunds it.
    pub async fn cancel_ticket(
        &self,
        key: &IdempotencyKey,
        ticket_id: &str,
    ) -> Result<CancelledTicket> {
        let http = self
            .request(
                Method::POST,
                &["tickets", ticket_id, "cancel"],
                Query::new(),
            )?
            .header(IDEMPOTENCY_KEY, key.as_str());
        self.client.fetch(http).await
    }

    /// `GET /v1/me`: the player and their balance.
    pub async fn me(&self) -> Result<Me> {
        self.get(&["me"], Query::new()).await
    }
}

fn check_lines(count: usize) -> Result<()> {
    if (1..=200).contains(&count) {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "{count} lines; a request takes 1 to 200"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bet_numbers_must_fit_their_type() {
        let one = Amount::from_minor(100);
        assert!(BetLine::new(BetCode::ThreeTop, "012", one).is_ok());
        assert!(BetLine::new(BetCode::Other("new".into()), "12345", one).is_ok());
        for (code, number) in [
            (BetCode::ThreeTop, "12"),
            (BetCode::TwoTop, "1a"),
            (BetCode::RunTop, ""),
            (BetCode::RunTop, "๑"),
            (BetCode::Other("new".into()), "x"),
        ] {
            assert!(BetLine::new(code, number, one).is_err(), "{number:?}");
        }
        assert!(BetLine::new(BetCode::RunTop, "1", Amount::ZERO).is_err());
    }

    #[test]
    fn sets_have_four_digits() {
        assert!(SetLine::new("0123", 1).is_ok());
        assert!(SetLine::new("123", 1).is_err());
        assert!(SetLine::new("0123", 0).is_err());
    }
}
