//! Lottery settings (ตั้งค่าหวย) under `/v1/admin/backoffice/huay`.
//!
//! These take the Bearer token of an admin or admin assistant, never the partner secret. An
//! assistant also needs the permission key of the menu: `settings_huay_*` to read and
//! `settings_huay_*_edit` to write.
//!
//! Money and rates are JSON **numbers** here, unlike in the rest of the API, and times are
//! Bangkok wall-clock text such as `2026-12-17 15:00:00`. Market keys look like `game_27` or
//! `room_18`; an unknown key gives empty lists, not an error.
//!
//! What the API Explorer does not describe takes or returns plain JSON; the documentation of
//! each such method says so.

use std::collections::HashMap;

use chrono::NaiveDate;
use reqwest::{Method, RequestBuilder};
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::{
    client::{HuayClient, Query, json_body},
    error::{ApiError, Error, Result},
    types::{BetCode, MarketKind, Secret, as_flag, as_number, flag, open_enum, opt_text},
};

/// Calls with an admin's access token. Made by [`HuayClient::admin`].
#[derive(Debug, Clone)]
pub struct Admin {
    client: HuayClient,
    token: Secret,
}

/// Query parameters as name–value pairs.
pub type Params<'a> = &'a [(&'a str, &'a str)];

/// Outcome of a change.
#[derive(Debug, Clone, Deserialize)]
pub struct Saved {
    /// Text to show to the user, usually Thai.
    pub message: Option<String>,
    /// Details, for the few changes that return some.
    pub data: Option<Value>,
}

/// What the signed-in user may do with a page of settings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Access {
    /// The agent whose settings these are; `None` means the system's own.
    pub selected_agent_id: Option<String>,
    /// Signed in as an admin.
    pub is_admin: bool,
    /// May choose another agent.
    pub can_pick_agent: bool,
    /// May change these settings.
    pub can_edit: bool,
    /// An admin locked them.
    pub is_locked: bool,
    /// May lock and unlock them.
    pub can_manage_lock: bool,
}

/// A market that settings can be chosen for.
#[derive(Debug, Clone, Deserialize)]
pub struct AdminMarket {
    /// Key such as `game_27` or `room_18`.
    pub market_key: String,
    /// Room number, for `room_*` markets.
    pub lottery_room_id: Option<i64>,
    /// Game number.
    pub game_id: Option<i64>,
    /// Name to show.
    pub title: String,
    /// Picture.
    pub image_url: Option<String>,
}

/// An agent that settings can be chosen for.
#[derive(Debug, Clone, Deserialize)]
pub struct AdminAgent {
    /// Id, for the `agent_id` of queries and changes.
    pub id: String,
    /// Login name.
    pub username: Option<String>,
    /// Code.
    pub code: Option<String>,
    /// The agent's domain.
    pub domain: Option<String>,
    /// Role.
    pub role: Option<String>,
}

/// The three kinds of payout rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateKind {
    /// Default rates (เรทจ่ายเริ่มต้น), `/default-rate`.
    Default,
    /// Rates by level (เรทจ่ายตามระดับ), `/step-rate`.
    Step,
    /// Lottery sets (เรทจ่ายหวยชุด), `/set-rate`.
    Set,
}

impl RateKind {
    fn path(self) -> &'static str {
        match self {
            Self::Default => "default-rate",
            Self::Step => "step-rate",
            Self::Set => "set-rate",
        }
    }
}

// ---- default rates ----

/// Filter of [`Admin::default_rates`].
#[derive(Debug, Clone, Default)]
pub struct DefaultRatesQuery {
    /// Market such as `game_27`.
    pub market_key: Option<String>,
    /// Agent whose rates to read; for admins. Without it, the system's own.
    pub agent_id: Option<String>,
    /// Only this game.
    pub game_id: Option<i64>,
    /// Page, from 1.
    pub page: Option<u32>,
    /// Page size.
    pub per_page: Option<u32>,
}

/// A page of default rates.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultRates {
    /// The rates, one per bet type.
    #[serde(rename = "data")]
    pub rows: Vec<DefaultRate>,
    /// How many there are on all pages.
    pub total: Option<u64>,
    /// This page, from 1.
    pub page: Option<u64>,
    /// Page size.
    pub per_page: Option<u64>,
    /// Markets to choose from.
    #[serde(default)]
    pub markets: Vec<AdminMarket>,
    /// Agents to choose from; empty unless [`Access::can_pick_agent`].
    #[serde(default)]
    pub agents: Vec<AdminAgent>,
    /// What the user may do.
    #[serde(flatten)]
    pub access: Access,
}

/// Payout and limits of a bet type in a market.
#[derive(Debug, Clone, Deserialize)]
pub struct DefaultRate {
    /// Id for updates.
    pub id: i64,
    /// Bet type number.
    pub play_type_id: i64,
    /// Bet type number within the room.
    pub play_type_room_id: Option<i64>,
    /// Bet type.
    pub code: BetCode,
    /// Name to show.
    pub title: String,
    /// Longer text.
    pub description: Option<String>,
    /// Agent the rate belongs to.
    pub agent_id: Option<String>,
    /// Market.
    pub market_key: Option<String>,
    /// Game number.
    pub game_id: Option<i64>,
    /// Room number, for `room_*` markets.
    pub lottery_room_id: Option<i64>,
    /// Group; the Explorer only shows `null`.
    #[serde(default, deserialize_with = "opt_text")]
    pub group_id: Option<String>,
    /// Payout per unit bet.
    pub jackpot_per_unit: Decimal,
    /// Smallest bet.
    pub minimum_play: Decimal,
    /// Largest bet.
    pub maximum_play: Decimal,
    /// Largest total per player.
    #[serde(rename = "limitByUser")]
    pub limit_by_user: Option<Decimal>,
    /// Time of the last change.
    #[serde(default, deserialize_with = "opt_text")]
    pub updated_at: Option<String>,
    /// Set by the agent, rather than the system's default.
    #[serde(default, deserialize_with = "flag")]
    pub is_custom: bool,
}

/// New values of a default rate. Start from the current one with `DefaultRateUpdate::from`.
#[derive(Debug, Clone, PartialEq)]
pub struct DefaultRateUpdate {
    /// The [`DefaultRate::id`].
    pub id: i64,
    /// Market.
    pub market_key: Option<String>,
    /// Agent whose rate changes. **Without it an admin changes the system's own rate.**
    pub agent_id: Option<String>,
    /// Bet type number.
    pub play_type_id: i64,
    /// Bet type number within the room.
    pub play_type_room_id: Option<i64>,
    /// Payout per unit bet.
    pub jackpot_per_unit: Decimal,
    /// Smallest bet.
    pub minimum_play: Decimal,
    /// Largest bet.
    pub maximum_play: Decimal,
    /// Largest total per player.
    pub limit_by_user: Option<Decimal>,
}

impl From<&DefaultRate> for DefaultRateUpdate {
    fn from(rate: &DefaultRate) -> Self {
        Self {
            id: rate.id,
            market_key: rate.market_key.clone(),
            agent_id: rate.agent_id.clone(),
            play_type_id: rate.play_type_id,
            play_type_room_id: rate.play_type_room_id,
            jackpot_per_unit: rate.jackpot_per_unit,
            minimum_play: rate.minimum_play,
            maximum_play: rate.maximum_play,
            limit_by_user: rate.limit_by_user,
        }
    }
}

// ---- rates by level ----

/// Rates by level: the more is bet on a number, the less it pays.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRates {
    /// Levels of each bet type.
    #[serde(rename = "data")]
    pub ladders: HashMap<BetCode, StepLadder>,
    /// The market these belong to.
    pub market_key: Option<String>,
    /// Markets to choose from.
    #[serde(default)]
    pub markets: Vec<AdminMarket>,
    /// Agents to choose from; empty unless [`Access::can_pick_agent`].
    #[serde(default)]
    pub agents: Vec<AdminAgent>,
    /// What the user may do.
    #[serde(flatten)]
    pub access: Access,
}

/// The levels of a bet type.
#[derive(Debug, Clone, PartialEq)]
pub struct StepLadder {
    /// Levels, in the order of the API.
    pub steps: Vec<RateStep>,
    /// Set by the agent, rather than the system's default.
    pub is_custom: bool,
}

/// One level.
#[derive(Debug, Clone, PartialEq)]
pub struct RateStep {
    /// Id for updates.
    pub id: i64,
    /// Total from which the level applies.
    pub minimum_play: Decimal,
    /// Total up to which it applies.
    pub maximum_play: Decimal,
    /// Payout per unit bet.
    pub jackpot_per_unit: Decimal,
}

impl<'de> Deserialize<'de> for StepLadder {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        /// The API sends a list per column.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Columns {
            id: Vec<i64>,
            minimum_play: Vec<Decimal>,
            maximum_play: Vec<Decimal>,
            jack_pot_per_unit: Vec<Decimal>,
            #[serde(default, deserialize_with = "flag")]
            is_custom: bool,
        }
        let c = Columns::deserialize(d)?;
        let lengths = [
            c.minimum_play.len(),
            c.maximum_play.len(),
            c.jack_pot_per_unit.len(),
        ];
        if lengths != [c.id.len(); 3] {
            return Err(serde::de::Error::custom("rate levels differ in length"));
        }
        let steps = (0..c.id.len())
            .map(|i| RateStep {
                id: c.id[i],
                minimum_play: c.minimum_play[i],
                maximum_play: c.maximum_play[i],
                jackpot_per_unit: c.jack_pot_per_unit[i],
            })
            .collect();
        Ok(Self {
            steps,
            is_custom: c.is_custom,
        })
    }
}

// ---- lottery sets ----

/// Price and prizes of a lottery set.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetRates {
    /// Markets to choose from.
    #[serde(default)]
    pub markets: Vec<AdminMarket>,
    /// Agents to choose from; empty unless [`Access::can_pick_agent`].
    #[serde(default)]
    pub agents: Vec<AdminAgent>,
    /// The market these belong to.
    pub market: Option<AdminMarket>,
    /// Price and prizes.
    pub config: Option<SetRateConfig>,
    /// The bet types that can have a prize.
    #[serde(default)]
    pub reward_codes: Vec<RewardCode>,
    /// What the user may do.
    #[serde(flatten)]
    pub access: Access,
}

/// Price and prizes of a lottery set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetRateConfig {
    /// Price of one set.
    #[serde(serialize_with = "as_number")]
    pub set_price: Decimal,
    /// Most sets per purchase.
    pub max_sets: u32,
    /// Most different numbers per purchase.
    pub max_set_lines: u32,
    /// Prize of each bet type.
    #[serde(serialize_with = "as_numbers")]
    pub set_rewards: HashMap<BetCode, Decimal>,
    /// Set by the agent, rather than the system's default. Only read, never sent.
    #[serde(
        default,
        rename = "is_custom",
        deserialize_with = "flag",
        skip_serializing
    )]
    pub is_custom: bool,
}

fn as_numbers<S: Serializer>(map: &HashMap<BetCode, Decimal>, s: S) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Number<'a>(#[serde(serialize_with = "as_number")] &'a Decimal);
    s.collect_map(map.iter().map(|(code, value)| (code, Number(value))))
}

/// A bet type that can have a prize.
#[derive(Debug, Clone, Deserialize)]
pub struct RewardCode {
    /// Bet type.
    pub code: BetCode,
    /// Name to show.
    pub title: String,
}

// ---- rounds and limited numbers ----

/// Filter of [`Admin::game_list`].
#[derive(Debug, Clone, Default)]
pub struct GameListQuery {
    /// List for checking bets, which fills in [`AdminRound::total_bet_amount`], instead of
    /// for limiting numbers.
    pub check_number: bool,
    /// Rounds that close on this date in Bangkok, or are still open.
    pub date: Option<NaiveDate>,
    /// Only this game.
    pub game_id: Option<i64>,
    /// Page, from 1.
    pub page: Option<u32>,
    /// Page size.
    pub per_page: Option<u32>,
}

/// A page of rounds.
#[derive(Debug, Clone, Deserialize)]
pub struct GameList {
    /// The rounds.
    #[serde(rename = "games")]
    pub rounds: Vec<AdminRound>,
    /// Names of the games by their number.
    #[serde(default, rename = "gameConstants")]
    pub game_names: HashMap<String, String>,
    /// Position in the list.
    pub pagination: Pagination,
}

/// A round in the settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminRound {
    /// Round id, for [`Admin::limited_numbers`] and [`Admin::check_number`].
    pub id: String,
    /// Name to show.
    pub title: String,
    /// Game number.
    pub game_id: Option<i64>,
    /// Market key.
    pub market_id: Option<String>,
    /// Status number. The Explorer does not explain the values.
    pub status: Option<i64>,
    /// When betting opens, Bangkok time.
    pub start_date: Option<String>,
    /// When betting closes, Bangkok time.
    pub end_date: Option<String>,
    /// How many numbers are limited.
    pub limit_count: Option<u64>,
    /// Total bet.
    pub total_bet_amount: Option<Decimal>,
    /// Total won.
    pub total_win_amount: Option<Decimal>,
    /// Picture.
    #[serde(rename = "image_url")]
    pub image_url: Option<String>,
}

/// Position in a list.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    /// Entries on all pages.
    pub total: u64,
    /// Page size.
    pub per_page: u64,
    /// This page, from 1.
    pub current_page: u64,
    /// Last page.
    pub last_page: u64,
}

/// What a limited number applies to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitScope {
    /// One round.
    #[default]
    Draw,
    /// Every round of the market.
    Market,
}

impl LimitScope {
    fn as_str(self) -> &'static str {
        match self {
            Self::Draw => "draw",
            Self::Market => "market",
        }
    }
}

/// Filter of [`Admin::limited_numbers`].
#[derive(Debug, Clone, Default)]
pub struct LimitedNumbersQuery {
    /// Limits of the round or of the whole market.
    pub scope: LimitScope,
    /// Only this bet type, a [`PlayType::id`].
    pub play_type_id: Option<i64>,
    /// Search text.
    pub search_number: Option<String>,
    /// Page, from 1.
    pub page: Option<u32>,
    /// Page size.
    pub per_page: Option<u32>,
}

/// The limited numbers (เลขอั้น) of a round.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitedNumbers {
    /// The round.
    #[serde(rename = "thaiSharedGame")]
    pub round: Option<AdminRound>,
    /// The bet types that can be limited.
    #[serde(default)]
    pub play_types: Vec<PlayType>,
    /// The limits.
    #[serde(rename = "limitData")]
    pub limits: Vec<LimitedNumber>,
    /// Limits set further up the line; the Explorer does not describe them.
    #[serde(default)]
    pub upline_limit_data: Vec<Value>,
    /// Position in the list.
    pub pagination: Option<Pagination>,
    /// What these limits apply to.
    pub limit_scope: Option<LimitScope>,
    /// Signed in as an admin.
    #[serde(default)]
    pub is_admin: bool,
}

/// A bet type with its number.
#[derive(Debug, Clone, Deserialize)]
pub struct PlayType {
    /// Number used by the settings.
    pub id: i64,
    /// Name to show.
    pub title: String,
    /// Bet type.
    pub code: BetCode,
}

/// A number with a limited payout.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitedNumber {
    /// Id for [`Admin::delete_limited_number`]; pass it back as it is.
    pub id: Value,
    /// The number.
    pub number: String,
    /// Payout per unit bet.
    pub jack_pot_per_unit: Option<Decimal>,
    /// Fields the Explorer does not name.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A number to limit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NumberLimit {
    /// Bet type, a [`PlayType::id`].
    pub play_type_id: i64,
    /// The number, with the digits its bet type needs.
    pub number: String,
    /// New payout per unit bet.
    #[serde(serialize_with = "as_number")]
    pub jack_pot_per_unit: Decimal,
}

/// Outcome of [`Admin::limit_numbers`]. Some may have failed although the call succeeded.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitOutcome {
    /// How many were saved.
    pub success_count: u64,
    /// How many were not.
    pub error_count: u64,
    /// Why not.
    #[serde(default)]
    pub errors: Vec<Value>,
}

/// Whether an agent's players are held to the numbers limited by SMLOT.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmlotPull {
    /// The agent.
    pub agent_id: Option<String>,
    /// On for this agent.
    pub enabled: bool,
    /// On for the whole system; without it the agent's setting has no effect.
    pub system_enabled: bool,
}

// ---- bets on numbers ----

open_enum! {
    /// Views of [`Admin::check_number`].
    CheckNumberView {
        /// Totals; typed as [`Admin::check_number_summary`].
        Summary = "summary",
        /// Bets by rate level.
        Rates = "rates",
        /// Numbers by total bet.
        Ranking = "ranking",
        /// Winning bets.
        Winners = "winners",
        /// Tickets (โพย) of players.
        UserPoys = "user-poys",
        /// One ticket.
        PoyDetail = "poy-detail",
        /// Tickets with a number.
        NumberPoys = "number-poys",
    }
}

/// Totals of a round.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckNumberSummary {
    /// The round.
    #[serde(rename = "thaiSharedGame")]
    pub round: Option<AdminRound>,
    /// The bet types of the round.
    #[serde(default)]
    pub play_types: Vec<PlayType>,
    /// Totals.
    #[serde(rename = "dashboardData")]
    pub totals: CheckNumberTotals,
    /// Total bet by group of bet types. The groups are not all bet codes: there are also
    /// `run` and `three_front_back`.
    #[serde(rename = "betTotalsByPlayType")]
    pub bet_totals: HashMap<String, Decimal>,
    /// The agent the totals are for; `None` for all.
    pub selected_agent_id: Option<String>,
    /// Agents to choose from.
    #[serde(default)]
    pub agents: Vec<AdminAgent>,
    /// Signed in as an admin.
    #[serde(default)]
    pub is_admin: bool,
}

/// Totals of a round.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckNumberTotals {
    /// Total bet.
    pub total_bet_amount: Decimal,
    /// Total won.
    pub total_win_amount: Decimal,
    /// How many different numbers were bet on.
    pub unique_numbers_count: u64,
}

/// What to export with [`Admin::export_check_number`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckNumberExport {
    /// The **round** id of [`AdminRound::id`], not a game number, whatever the API calls it.
    #[serde(rename = "gameId")]
    pub round_id: String,
    /// Only this bet type, a [`PlayType::id`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play_type_id: Option<i64>,
    /// Only numbers with this text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_number: Option<String>,
    /// Only this agent's line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
}

/// An exported table. The API sends rows, not a file.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTable {
    /// Rows; the first one is the header.
    #[serde(rename = "exportData")]
    pub rows: Vec<Vec<Value>>,
    /// Suggested name for an `.xlsx` file.
    pub file_name: String,
}

// ---- announcements, rules, lotteries ----

/// Filter of [`Admin::announcements`].
#[derive(Debug, Clone, Default)]
pub struct AnnouncementsQuery {
    /// Page, from 1.
    pub page: Option<u32>,
    /// Page size.
    pub per_page: Option<u32>,
    /// Search text.
    pub search: Option<String>,
    /// Only shown (`true`) or hidden (`false`) ones.
    pub active: Option<bool>,
}

/// A page of announcements.
#[derive(Debug, Clone, Deserialize)]
pub struct Announcements {
    /// The announcements.
    #[serde(rename = "data")]
    pub items: Vec<Announcement>,
    /// Entries on all pages.
    pub total: u64,
    /// This page, from 1.
    pub current_page: u64,
    /// Page size.
    pub per_page: Option<u64>,
    /// Last page; 0 when there are no entries.
    pub last_page: u64,
}

/// An announcement (ประกาศหวย).
#[derive(Debug, Clone, Deserialize)]
pub struct Announcement {
    /// Id.
    pub id: String,
    /// Title.
    pub name: String,
    /// Shown to players.
    #[serde(rename = "status", deserialize_with = "flag")]
    pub active: bool,
    /// Text or HTML. Clean it before showing it on a page.
    pub description: Option<String>,
    /// Creation time, Bangkok time.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
}

/// Content of an announcement.
#[derive(Debug, Clone, Serialize)]
pub struct AnnouncementInput {
    /// Title.
    pub name: String,
    /// Show it to players.
    #[serde(rename = "status", serialize_with = "as_flag")]
    pub active: bool,
    /// Text or HTML.
    pub description: String,
}

/// Filter of [`Admin::game_rules`].
#[derive(Debug, Clone, Default)]
pub struct GameRulesQuery {
    /// Only rules that are shown (`true`) or hidden (`false`).
    pub active: Option<bool>,
    /// Only the rule of this room.
    pub room_id: Option<i64>,
    /// Only this game.
    pub game_id: Option<i64>,
}

/// Rules of a lottery (กติกาหวย).
#[derive(Debug, Clone, Deserialize)]
pub struct GameRule {
    /// Id.
    pub id: String,
    /// Room the rule is for.
    pub lottery_room_id: Option<i64>,
    /// Market key.
    pub market_id: Option<String>,
    /// Game number.
    pub game_id: Option<i64>,
    /// Name to show.
    pub title: Option<String>,
    /// Name of the room.
    pub room_title: Option<String>,
    /// Number of the lottery type.
    pub lottery_type_id: Option<i64>,
    /// Name of the lottery type.
    pub type_name: Option<String>,
    /// Picture.
    pub image_url: Option<String>,
    /// Who wrote it.
    #[serde(default, deserialize_with = "opt_text")]
    pub user_id: Option<String>,
    /// Creation time, Bangkok time.
    #[serde(default, deserialize_with = "opt_text")]
    pub created_at: Option<String>,
    /// Shown to players.
    #[serde(rename = "status", deserialize_with = "flag")]
    pub active: bool,
    /// HTML. Clean it before showing it on a page.
    pub content: Option<String>,
    /// Time of the last change, Bangkok time.
    #[serde(default, deserialize_with = "opt_text")]
    pub updated_at: Option<String>,
}

/// A lottery and whether it is on.
#[derive(Debug, Clone, Deserialize)]
pub struct Game {
    /// Game number. Several markets can share one.
    pub game_id: i64,
    /// Room number, for `room_*` markets.
    pub lottery_room_id: Option<i64>,
    /// Market key.
    pub market_id: String,
    /// Name to show.
    pub title: String,
    /// Ordinary lottery or set.
    pub game_type: MarketKind,
    /// On.
    #[serde(rename = "status", deserialize_with = "flag")]
    pub active: bool,
    /// Picture.
    pub image_url: Option<String>,
}

/// A type of lottery and whether it is on.
#[derive(Debug, Clone, Deserialize)]
pub struct GameType {
    /// The type.
    pub game_type: MarketKind,
    /// On.
    #[serde(rename = "status", deserialize_with = "flag")]
    pub active: bool,
    /// Id of the setting; `None` while the default applies.
    #[serde(default, deserialize_with = "opt_text")]
    pub id: Option<String>,
    /// Agent the setting belongs to.
    pub agent_id: Option<String>,
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

impl Admin {
    pub(crate) fn new(client: HuayClient, token: Secret) -> Self {
        Self { client, token }
    }

    fn request(&self, method: Method, path: &[&str], query: Query) -> Result<RequestBuilder> {
        let mut segments = vec!["v1", "admin", "backoffice", "huay"];
        segments.extend(path);
        let url = self.client.url(&segments, query)?;
        Ok(self.client.bearer(&self.token, method, url))
    }

    /// Sends a request and reads the `{success, data?, message?}` around the answer.
    async fn fetch<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        #[derive(Deserialize)]
        struct Envelope {
            success: Option<bool>,
        }
        let raw = self.client.fetch_raw(request).await?;
        let envelope: Option<Envelope> = raw.json()?;
        if envelope.and_then(|e| e.success) == Some(false) {
            let error = ApiError::from_body(raw.status, &raw.body);
            return Err(Error::Api(Box::new(error)));
        }
        raw.json()
    }

    async fn get<T: DeserializeOwned>(&self, path: &[&str], query: Query) -> Result<T> {
        self.fetch(self.request(Method::GET, path, query)?).await
    }

    async fn get_data<T: DeserializeOwned>(&self, path: &[&str], query: Query) -> Result<T> {
        Ok(self.get::<Data<T>>(path, query).await?.data)
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &[&str],
        body: &impl Serialize,
    ) -> Result<T> {
        let request = self.request(method, path, Query::new())?;
        self.fetch(json_body(request, body)?).await
    }

    // ---- rates ----

    /// `GET /default-rate`: default payout rates (เรทจ่ายเริ่มต้น).
    pub async fn default_rates(&self, query: &DefaultRatesQuery) -> Result<DefaultRates> {
        let params = Query::new()
            .maybe("marketKey", query.market_key.as_ref())
            .maybe("agentId", query.agent_id.as_ref())
            .maybe("gameId", query.game_id)
            .maybe("page", query.page)
            .maybe("perPage", query.per_page);
        self.get_data(&["default-rate"], params).await
    }

    /// `POST /default-rate` with action `update`: changes one rate.
    pub async fn update_default_rate(&self, update: &DefaultRateUpdate) -> Result<Saved> {
        #[derive(Serialize)]
        struct Row {
            play_type_id: i64,
            #[serde(skip_serializing_if = "Option::is_none")]
            play_type_room_id: Option<i64>,
            #[serde(serialize_with = "as_number")]
            jackpot_per_unit: Decimal,
            #[serde(serialize_with = "as_number")]
            minimum_play: Decimal,
            #[serde(serialize_with = "as_number")]
            maximum_play: Decimal,
        }
        #[derive(Serialize)]
        struct Limit(#[serde(serialize_with = "as_number")] Decimal);

        let mut data = to_value(&Row {
            play_type_id: update.play_type_id,
            play_type_room_id: update.play_type_room_id,
            jackpot_per_unit: update.jackpot_per_unit,
            minimum_play: update.minimum_play,
            maximum_play: update.maximum_play,
        })?;
        if let Some(limit) = update.limit_by_user {
            data["limitByUser"] = to_value(&Limit(limit))?;
        }
        let mut body = json!({ "action": "update", "id": update.id, "data": data });
        set_target(
            &mut body,
            update.market_key.as_deref(),
            update.agent_id.as_deref(),
        );
        self.rate_action(RateKind::Default, &body).await
    }

    /// `GET /step-rate`: payout rates by level (เรทจ่ายตามระดับ). Not for lottery sets.
    pub async fn step_rates(
        &self,
        market_key: Option<&str>,
        agent_id: Option<&str>,
    ) -> Result<StepRates> {
        self.get(&["step-rate"], target(market_key, agent_id)).await
    }

    /// `POST /step-rate`: changes one level. Without an agent, an admin changes the system's
    /// own rates.
    pub async fn update_step_rate(
        &self,
        step: &RateStep,
        market_key: Option<&str>,
        agent_id: Option<&str>,
    ) -> Result<Saved> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Step {
            id: i64,
            #[serde(serialize_with = "as_number")]
            minimum_play: Decimal,
            #[serde(serialize_with = "as_number")]
            maximum_play: Decimal,
            #[serde(serialize_with = "as_number")]
            jack_pot_per_unit: Decimal,
        }
        let mut body = to_value(&Step {
            id: step.id,
            minimum_play: step.minimum_play,
            maximum_play: step.maximum_play,
            jack_pot_per_unit: step.jackpot_per_unit,
        })?;
        set_target(&mut body, market_key, agent_id);
        self.rate_action(RateKind::Step, &body).await
    }

    /// `GET /set-rate`: price and prizes of lottery sets (เรทจ่ายหวยชุด).
    pub async fn set_rates(
        &self,
        market_key: Option<&str>,
        agent_id: Option<&str>,
    ) -> Result<SetRates> {
        self.get_data(&["set-rate"], target(market_key, agent_id))
            .await
    }

    /// `POST /set-rate` with action `update`. Without an agent, an admin changes the
    /// system's own rates.
    pub async fn update_set_rate(
        &self,
        market_key: &str,
        agent_id: Option<&str>,
        config: &SetRateConfig,
    ) -> Result<Saved> {
        let mut body = json!({ "action": "update", "data": to_value(config)? });
        set_target(&mut body, Some(market_key), agent_id);
        self.rate_action(RateKind::Set, &body).await
    }

    /// Action `set_lock`: keeps an agent from changing its rates, or lets it again. For
    /// admins.
    pub async fn lock_rates(&self, kind: RateKind, agent_id: &str, locked: bool) -> Result<Saved> {
        let body = json!({ "action": "set_lock", "agentId": agent_id, "locked": locked });
        self.rate_action(kind, &body).await
    }

    /// Any other action on rates, as plain JSON: `copy_default`, `copy_to_markets`,
    /// `reset_to_default` and `reset_to_factory` (not for sets). The Explorer names them
    /// without their fields. They overwrite many rates at once.
    pub async fn rate_action(&self, kind: RateKind, body: &impl Serialize) -> Result<Saved> {
        self.send(Method::POST, &[kind.path()], body).await
    }

    // ---- limited numbers ----

    /// `GET /game-list`: the rounds whose numbers can be limited or checked.
    pub async fn game_list(&self, query: &GameListQuery) -> Result<GameList> {
        let params = Query::new()
            .maybe("listMode", query.check_number.then_some("check-number"))
            .maybe("date", query.date)
            .maybe("gameId", query.game_id)
            .maybe("page", query.page)
            .maybe("perPage", query.per_page);
        self.get_data(&["game-list"], params).await
    }

    /// `GET /set-number/{id}`: limited numbers (เลขอั้น) of a round.
    pub async fn limited_numbers(
        &self,
        round_id: &str,
        query: &LimitedNumbersQuery,
    ) -> Result<LimitedNumbers> {
        let params = Query::new()
            .with("scope", query.scope.as_str())
            .maybe("playTypeId", query.play_type_id)
            .maybe("searchNumber", query.search_number.as_ref())
            .maybe("page", query.page)
            .maybe("perPage", query.per_page);
        self.get_data(&["set-number", round_id], params).await
    }

    /// `POST /set-number/{id}` with action `create_bulk`: limits numbers, in this market or
    /// in all of them.
    pub async fn limit_numbers(
        &self,
        round_id: &str,
        scope: LimitScope,
        limits: &[NumberLimit],
        copy_to_all_markets: bool,
    ) -> Result<LimitOutcome> {
        let data = json!({ "items": to_value(limits)?, "copyToAllMarkets": copy_to_all_markets });
        let body = json!({ "action": "create_bulk", "scope": scope, "data": data });
        let path = ["set-number", round_id];
        Ok(self
            .send::<Data<LimitOutcome>>(Method::POST, &path, &body)
            .await?
            .data)
    }

    /// `POST /set-number/{id}` with action `delete`: removes the limit of a number.
    pub async fn delete_limited_number(
        &self,
        round_id: &str,
        scope: LimitScope,
        limit_id: &Value,
    ) -> Result<Saved> {
        let body = json!({ "action": "delete", "scope": scope, "data": { "id": limit_id } });
        self.limited_number_action(round_id, &body).await
    }

    /// `POST /set-number/{id}` with action `close`: takes no more bets on a limited number.
    pub async fn close_limited_number(
        &self,
        round_id: &str,
        scope: LimitScope,
        limit_id: &Value,
    ) -> Result<Saved> {
        let body = json!({ "action": "close", "scope": scope, "data": { "id": limit_id } });
        self.limited_number_action(round_id, &body).await
    }

    /// Any other action on limited numbers, as plain JSON: `create`, `update`,
    /// `copy_to_markets`, `delete_from_markets` and `delete_from_rooms`. The Explorer names
    /// them without their fields.
    pub async fn limited_number_action(
        &self,
        round_id: &str,
        body: &impl Serialize,
    ) -> Result<Saved> {
        self.send(Method::POST, &["set-number", round_id], body)
            .await
    }

    /// `GET /smlot-pull`: whether numbers limited by SMLOT apply.
    pub async fn smlot_pull(&self) -> Result<SmlotPull> {
        self.get_data(&["smlot-pull"], Query::new()).await
    }

    /// `PUT /smlot-pull`. The Explorer does not describe the body.
    pub async fn save_smlot_pull(&self, body: &impl Serialize) -> Result<Saved> {
        self.send(Method::PUT, &["smlot-pull"], body).await
    }

    // ---- bets on numbers ----

    /// `GET /check-number/{id}?view=summary`: totals bet on a round (เช็คเลขแทงทั้งหมด), of
    /// one agent's line or of all.
    pub async fn check_number_summary(
        &self,
        round_id: &str,
        agent_id: Option<&str>,
    ) -> Result<CheckNumberSummary> {
        let params = Query::new()
            .with("view", CheckNumberView::Summary)
            .maybe("agentId", agent_id);
        self.get_data(&["check-number", round_id], params).await
    }

    /// `GET /check-number/{id}`: any view, as the plain JSON in `data`. The Explorer
    /// describes only the summary. `params` can hold `agentId` and what else a view takes.
    pub async fn check_number(
        &self,
        round_id: &str,
        view: &CheckNumberView,
        params: Params<'_>,
    ) -> Result<Value> {
        let query = Query::from(params).with("view", view);
        self.get_data(&["check-number", round_id], query).await
    }

    /// `POST /check-number/export`: the numbers of a round as a table. Changes nothing, but
    /// needs `settings_huay_check_number_edit`.
    pub async fn export_check_number(&self, export: &CheckNumberExport) -> Result<ExportTable> {
        let path = ["check-number", "export"];
        Ok(self
            .send::<Data<ExportTable>>(Method::POST, &path, export)
            .await?
            .data)
    }

    // ---- announcements ----

    /// `GET /announce`: announcements (ประกาศหวย), which are the same for all agents.
    pub async fn announcements(&self, query: &AnnouncementsQuery) -> Result<Announcements> {
        let params = Query::new()
            .maybe("page", query.page)
            .maybe("perPage", query.per_page)
            .maybe("search", query.search.as_ref())
            .maybe("status", query.active.map(u8::from));
        self.get_data(&["announce"], params).await
    }

    /// `POST /announce`
    pub async fn create_announcement(&self, input: &AnnouncementInput) -> Result<Announcement> {
        Ok(self
            .send::<Data<Announcement>>(Method::POST, &["announce"], input)
            .await?
            .data)
    }

    /// `GET /announce/{id}`. The Explorer does not describe the answer, so it is plain JSON.
    pub async fn announcement(&self, id: &str) -> Result<Value> {
        self.get(&["announce", id], Query::new()).await
    }

    /// `PUT /announce/{id}`
    pub async fn update_announcement(&self, id: &str, input: &AnnouncementInput) -> Result<Saved> {
        self.send(Method::PUT, &["announce", id], input).await
    }

    /// `DELETE /announce/{id}`
    pub async fn delete_announcement(&self, id: &str) -> Result<Saved> {
        let request = self.request(Method::DELETE, &["announce", id], Query::new())?;
        self.fetch(request).await
    }

    // ---- rules ----

    /// `GET /game-rules`: rules of the lotteries (กติกาหวย); for admins and assistants.
    pub async fn game_rules(&self, query: &GameRulesQuery) -> Result<Vec<GameRule>> {
        /// With `roomId` the API may send the rule itself instead of a list.
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Rules {
            Many(Vec<GameRule>),
            One(Box<GameRule>),
        }
        let params = Query::new()
            .maybe("status", query.active.map(u8::from))
            .maybe("roomId", query.room_id)
            .maybe("gameId", query.game_id);
        Ok(
            match self
                .get_data::<Option<Rules>>(&["game-rules"], params)
                .await?
            {
                Some(Rules::Many(rules)) => rules,
                Some(Rules::One(rule)) => vec![*rule],
                None => Vec::new(),
            },
        )
    }

    /// `POST /game-rules`: sets the rule of a room, replacing the one it has.
    pub async fn save_game_rule(&self, room_id: i64, content: &str, active: bool) -> Result<Saved> {
        let body = json!({
            "lottery_room_id": room_id, "content": content, "status": u8::from(active)
        });
        self.send(Method::POST, &["game-rules"], &body).await
    }

    /// `PUT /game-rules`: changes a rule by its id; `None` keeps it shown or hidden.
    pub async fn update_game_rule(
        &self,
        id: &str,
        content: &str,
        active: Option<bool>,
    ) -> Result<Saved> {
        let mut body = json!({ "id": id, "content": content });
        if let Some(active) = active {
            body["status"] = json!(u8::from(active));
        }
        self.send(Method::PUT, &["game-rules"], &body).await
    }

    /// `DELETE /game-rules?id=`
    pub async fn delete_game_rule(&self, id: &str) -> Result<Saved> {
        let query = Query::new().with("id", id);
        self.fetch(self.request(Method::DELETE, &["game-rules"], query)?)
            .await
    }

    /// `GET /scheduler`: the rooms that rules can be written for. The Explorer names this
    /// endpoint without describing it, so the answer is plain JSON.
    pub async fn scheduler(&self, params: Params<'_>) -> Result<Value> {
        self.get(&["scheduler"], Query::from(params)).await
    }

    // ---- lotteries ----

    /// `GET /games`: the lotteries of a type (จัดการรายชื่อหวย). Admins can read an agent's;
    /// without one they read the system's own.
    pub async fn games(&self, game_type: &MarketKind, agent_id: Option<&str>) -> Result<Vec<Game>> {
        let params = Query::new()
            .with("game_type", game_type)
            .maybe("agentUserId", agent_id);
        self.get_data(&["games"], params).await
    }

    /// `PUT /games`: turns a lottery on or off. **Without an agent, an admin does so for the
    /// whole system.**
    pub async fn set_game_active(
        &self,
        game: &Game,
        active: bool,
        agent_id: Option<&str>,
    ) -> Result<Saved> {
        let mut body = json!({
            "game_id": game.game_id,
            "market_id": game.market_id,
            "game_type": game.game_type,
            "title": game.title,
            "status": u8::from(active),
        });
        if let Some(agent) = agent_id {
            body["agentUserId"] = json!(agent);
        }
        self.send(Method::PUT, &["games"], &body).await
    }

    /// `GET /game-types`: the types of lotteries.
    pub async fn game_types(&self) -> Result<Vec<GameType>> {
        self.get_data(&["game-types"], Query::new()).await
    }

    /// `PUT /game-types`; admins only. The Explorer does not describe the body.
    pub async fn save_game_types(&self, body: &impl Serialize) -> Result<Saved> {
        self.send(Method::PUT, &["game-types"], body).await
    }
}

fn target(market_key: Option<&str>, agent_id: Option<&str>) -> Query {
    Query::new()
        .maybe("marketKey", market_key)
        .maybe("agentId", agent_id)
}

fn set_target(body: &mut Value, market_key: Option<&str>, agent_id: Option<&str>) {
    for (name, value) in [("marketKey", market_key), ("agentId", agent_id)] {
        if let Some(value) = value {
            body[name] = json!(value);
        }
    }
}

fn to_value(body: &(impl Serialize + ?Sized)) -> Result<Value> {
    serde_json::to_value(body).map_err(|e| Error::Invalid(e.to_string()))
}
