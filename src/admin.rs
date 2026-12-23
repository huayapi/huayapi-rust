//! Lottery settings (ตั้งค่าหวย) under `/v1/admin/backoffice/huay`.
//!
//! These take the Bearer token of an admin or admin assistant, never the partner secret. An
//! assistant also needs the permission key of the menu: `settings_huay_*` to read and
//! `settings_huay_*_edit` to write.
//!
//! The reference lists these endpoints without their fields, so bodies and answers are plain
//! JSON: pass `json!({…})` or your own `Serialize` type, and read the answer with
//! [`serde_json::from_value`]. The fields are described in the API Explorer. Every `GET`
//! takes query parameters; pass `&[]` for none.

use reqwest::{Method, RequestBuilder};
use serde::Serialize;
use serde_json::Value;

use crate::{
    client::{HuayClient, Query, RawResponse, json_body},
    error::Result,
    types::Secret,
};

/// Calls with an admin's access token. Made by [`HuayClient::admin`].
#[derive(Debug, Clone)]
pub struct Admin {
    client: HuayClient,
    token: Secret,
}

/// Query parameters as name–value pairs.
pub type Params<'a> = &'a [(&'a str, &'a str)];

impl Admin {
    pub(crate) fn new(client: HuayClient, token: Secret) -> Self {
        Self { client, token }
    }

    fn request(&self, method: Method, path: &[&str], query: Params<'_>) -> Result<RequestBuilder> {
        let mut segments = vec!["v1", "admin", "backoffice", "huay"];
        segments.extend(path);
        let url = self.client.url(&segments, Query::from(query))?;
        Ok(self.client.bearer(&self.token, method, url))
    }

    async fn get(&self, path: &[&str], query: Params<'_>) -> Result<Value> {
        let request = self.request(Method::GET, path, query)?;
        self.client.fetch(request).await
    }

    async fn send(&self, method: Method, path: &[&str], body: &impl Serialize) -> Result<Value> {
        let request = self.request(method, path, &[])?;
        self.client.fetch(json_body(request, body)?).await
    }

    /// `GET /default-rate`: default payout rates (เรทจ่ายเริ่มต้น).
    pub async fn default_rate(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["default-rate"], query).await
    }

    /// `POST /default-rate`
    pub async fn save_default_rate(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::POST, &["default-rate"], body).await
    }

    /// `GET /step-rate`: payout rates by level (เรทจ่ายตามระดับ).
    pub async fn step_rate(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["step-rate"], query).await
    }

    /// `POST /step-rate`
    pub async fn save_step_rate(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::POST, &["step-rate"], body).await
    }

    /// `GET /set-rate`: payout rates of lottery sets (เรทจ่ายหวยชุด).
    pub async fn set_rate(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["set-rate"], query).await
    }

    /// `POST /set-rate`
    pub async fn save_set_rate(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::POST, &["set-rate"], body).await
    }

    /// `GET /game-list`: the lotteries whose numbers can be limited (ตั้งเลขอั้น).
    pub async fn game_list(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["game-list"], query).await
    }

    /// `GET /set-number/{id}`: limited numbers of a lottery.
    pub async fn limited_numbers(&self, id: &str, query: Params<'_>) -> Result<Value> {
        self.get(&["set-number", id], query).await
    }

    /// `POST /set-number/{id}`
    pub async fn save_limited_numbers(&self, id: &str, body: &impl Serialize) -> Result<Value> {
        self.send(Method::POST, &["set-number", id], body).await
    }

    /// `GET /smlot-pull`
    pub async fn smlot_pull(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["smlot-pull"], query).await
    }

    /// `PUT /smlot-pull`
    pub async fn save_smlot_pull(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::PUT, &["smlot-pull"], body).await
    }

    /// `GET /check-number/{id}?view=`: all numbers bet on (เช็คเลขแทงทั้งหมด).
    pub async fn check_number(&self, id: &str, view: Option<&str>) -> Result<Value> {
        let query: Vec<_> = view.map(|v| ("view", v)).into_iter().collect();
        self.get(&["check-number", id], &query).await
    }

    /// `POST /check-number/export`. The format is not described, so the answer comes as is.
    pub async fn export_check_number(&self, body: &impl Serialize) -> Result<RawResponse> {
        let request = self.request(Method::POST, &["check-number", "export"], &[])?;
        self.client.fetch_raw(json_body(request, body)?).await
    }

    /// `GET /announce`: announcements (ประกาศหวย).
    pub async fn announcements(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["announce"], query).await
    }

    /// `POST /announce`
    pub async fn create_announcement(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::POST, &["announce"], body).await
    }

    /// `GET /announce/{id}`
    pub async fn announcement(&self, id: &str) -> Result<Value> {
        self.get(&["announce", id], &[]).await
    }

    /// `PUT /announce/{id}`
    pub async fn update_announcement(&self, id: &str, body: &impl Serialize) -> Result<Value> {
        self.send(Method::PUT, &["announce", id], body).await
    }

    /// `DELETE /announce/{id}`
    pub async fn delete_announcement(&self, id: &str) -> Result<Value> {
        let request = self.request(Method::DELETE, &["announce", id], &[])?;
        self.client.fetch(request).await
    }

    /// `GET /game-rules`: rules of the lotteries (กติกาหวย); needs the admin role.
    pub async fn game_rules(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["game-rules"], query).await
    }

    /// `POST /game-rules`
    pub async fn create_game_rule(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::POST, &["game-rules"], body).await
    }

    /// `PUT /game-rules`
    pub async fn update_game_rule(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::PUT, &["game-rules"], body).await
    }

    /// `DELETE /game-rules`. The reference does not tell whether the rule is named in the
    /// query or in the body, so both can be given.
    pub async fn delete_game_rule(&self, query: Params<'_>, body: Option<&Value>) -> Result<Value> {
        let mut request = self.request(Method::DELETE, &["game-rules"], query)?;
        if let Some(body) = body {
            request = json_body(request, body)?;
        }
        self.client.fetch(request).await
    }

    /// `GET /games`: the list of lotteries (จัดการรายชื่อหวย).
    pub async fn games(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["games"], query).await
    }

    /// `PUT /games`
    pub async fn save_games(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::PUT, &["games"], body).await
    }

    /// `GET /game-types`
    pub async fn game_types(&self, query: Params<'_>) -> Result<Value> {
        self.get(&["game-types"], query).await
    }

    /// `PUT /game-types`; admins only.
    pub async fn save_game_types(&self, body: &impl Serialize) -> Result<Value> {
        self.send(Method::PUT, &["game-types"], body).await
    }
}
