use std::{sync::Arc, time::Duration};

use chrono::NaiveDate;
use reqwest::{Method, RequestBuilder, StatusCode, Url, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    admin::Admin,
    error::{ApiError, Error, Result},
    member::{Member, PublicRound, Session, TokenPair},
    partner::Partner,
    signature::{
        HEADER_NONCE, HEADER_SIGNATURE, HEADER_TENANT, HEADER_TIMESTAMP, canonical_json, sign,
        unix_now,
    },
    types::{Page, Secret, flag, opt_text},
};

/// Connection to one Huay tenant. Cheap to clone; clones share the connection pool.
#[derive(Debug, Clone)]
pub struct HuayClient {
    http: reqwest::Client,
    base: Url,
    tenant: Arc<str>,
}

/// Configures a [`HuayClient`].
#[derive(Debug)]
pub struct ClientBuilder {
    base_url: String,
    tenant: String,
    timeout: Duration,
    http: Option<reqwest::Client>,
}

impl ClientBuilder {
    /// Time limit of a whole request; 30 seconds by default. Ignored with [`Self::http_client`].
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Uses your own HTTP client, for example with a proxy or extra default headers.
    ///
    /// Turn redirects off in it: the default client does, so that signed requests and
    /// tokens never follow one to another host.
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Checks the settings and builds the client.
    pub fn build(self) -> Result<HuayClient> {
        let base = Url::parse(&self.base_url)
            .map_err(|e| Error::Invalid(format!("base URL {:?}: {e}", self.base_url)))?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(Error::Invalid("base URL must be http or https".into()));
        }
        if self.tenant.is_empty() || header::HeaderValue::from_str(&self.tenant).is_err() {
            return Err(Error::Invalid(format!("tenant {:?}", self.tenant)));
        }
        let http = match self.http {
            Some(http) => http,
            None => reqwest::Client::builder()
                .timeout(self.timeout)
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        };
        Ok(HuayClient {
            http,
            base,
            tenant: self.tenant.into(),
        })
    }
}

/// A successful answer.
pub(crate) struct RawResponse {
    pub(crate) status: StatusCode,
    pub(crate) body: Vec<u8>,
}

impl RawResponse {
    /// Parses the body as JSON; an empty body reads as `null`.
    pub(crate) fn json<T: DeserializeOwned>(&self) -> Result<T> {
        let body: &[u8] = if self.body.is_empty() {
            b"null"
        } else {
            &self.body
        };
        serde_json::from_slice(body).map_err(|source| Error::Decode {
            source,
            body: Secret::new(String::from_utf8_lossy(&self.body)),
        })
    }
}

/// Query parameters; absent ones are left out.
#[derive(Default)]
pub(crate) struct Query(Vec<(String, String)>);

impl Query {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with(mut self, name: &str, value: impl ToString) -> Self {
        self.0.push((name.to_owned(), value.to_string()));
        self
    }

    pub(crate) fn maybe(self, name: &str, value: Option<impl ToString>) -> Self {
        match value {
            Some(value) => self.with(name, value),
            None => self,
        }
    }
}

impl From<&[(&str, &str)]> for Query {
    fn from(pairs: &[(&str, &str)]) -> Self {
        pairs.iter().fold(Self::new(), |q, (k, v)| q.with(k, v))
    }
}

/// Outcome of [`HuayClient::admin_login`].
#[derive(Debug, Clone)]
pub enum Login {
    /// Signed in.
    Done(AdminSession),
    /// The account has two-factor authentication: go on with
    /// [`HuayClient::admin_login_2fa`].
    TwoFactor(TwoFactorChallenge),
}

/// Tokens of an admin or assistant.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminSession {
    /// Bearer token for [`HuayClient::admin`].
    pub access_token: Secret,
    /// For [`HuayClient::refresh_token`].
    pub refresh_token: Secret,
    /// Seconds until the access token expires, usually 900.
    pub expires_in: u64,
    /// How many older sessions this login ended.
    pub replaced_sessions: Option<u64>,
}

/// A login that waits for the second factor.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwoFactorChallenge {
    #[serde(default, rename = "requires2fa", deserialize_with = "flag")]
    requires2fa: bool,
    /// Names the login to finish.
    #[serde(default, deserialize_with = "opt_text")]
    pub challenge_id: Option<String>,
}

/// The business date Huay is in at a moment, for [`PublicRoundsQuery`] and
/// [`HuayClient::latest_result`].
///
/// The day changes at 06:00 Bangkok time, not at midnight, as in the API Explorer's sample
/// code.
pub fn business_date(at: std::time::SystemTime) -> NaiveDate {
    let seconds = at
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // 06:00 in Bangkok is 23:00 UTC of the day before.
    let days = (seconds + 3600) / 86_400;
    NaiveDate::default() + chrono::Days::new(days)
}

/// Filter of [`HuayClient::public_rounds`].
#[derive(Debug, Clone)]
pub struct PublicRoundsQuery {
    /// Business date.
    pub date: NaiveDate,
    /// Only this market.
    pub market_id: Option<String>,
    /// Page size, up to 1000.
    pub limit: Option<u32>,
    /// `next` of the previous page.
    pub after: Option<String>,
}

impl PublicRoundsQuery {
    /// All rounds of a date.
    pub fn new(date: NaiveDate) -> Self {
        Self {
            date,
            market_id: None,
            limit: None,
            after: None,
        }
    }
}

impl HuayClient {
    /// A client with default settings. `base_url` is the `{API_BASE}` of the reference.
    pub fn new(base_url: impl Into<String>, tenant: impl Into<String>) -> Result<Self> {
        Self::builder(base_url, tenant).build()
    }

    /// Starts configuring a client.
    pub fn builder(base_url: impl Into<String>, tenant: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            base_url: base_url.into(),
            tenant: tenant.into(),
            timeout: Duration::from_secs(30),
            http: None,
        }
    }

    /// Signed calls of a partner's server. Never use the secret in a frontend.
    pub fn partner(&self, partner_id: impl Into<String>, secret: impl Into<Secret>) -> Partner {
        Partner::new(self.clone(), partner_id.into(), secret.into())
    }

    /// Calls on behalf of a player, with the access token of a [`Session`].
    pub fn member(&self, access_token: impl Into<Secret>) -> Member {
        Member::new(self.clone(), access_token.into())
    }

    /// Lottery settings, with the access token of an admin or admin assistant.
    pub fn admin(&self, access_token: impl Into<Secret>) -> Admin {
        Admin::new(self.clone(), access_token.into())
    }

    /// `GET /v1/partner/session`: trades the token of a `loginUrl` for a player session.
    /// The token works once, within 60 seconds.
    pub async fn session(&self, token: &str) -> Result<Session> {
        let query = Query::new().with("token", token);
        let url = self.url(&["v1", "partner", "session"], query)?;
        self.fetch(self.http.get(url)).await
    }

    /// `POST /v1/partner/session/exchange`: same as [`Self::session`], but keeps the token
    /// out of URLs and access logs.
    pub async fn exchange_session(&self, token: &str) -> Result<Session> {
        let url = self.url(&["v1", "partner", "session", "exchange"], Query::new())?;
        self.fetch(json_body(self.http.post(url), &json!({ "token": token }))?)
            .await
    }

    /// `POST /v1/auth/token`: renews the access token of a player, admin or assistant.
    pub async fn refresh_token(&self, refresh_token: &str) -> Result<TokenPair> {
        let url = self.url(&["v1", "auth", "token"], Query::new())?;
        let body = json!({ "refreshToken": refresh_token });
        self.fetch(json_body(self.http.post(url), &body)?).await
    }

    /// `POST /v1/auth/login`: signs an admin or assistant in, for [`Self::admin`].
    pub async fn admin_login(&self, username: &str, password: &str) -> Result<Login> {
        let url = self.url(&["v1", "auth", "login"], Query::new())?;
        let body = json!({ "tenantId": &*self.tenant, "username": username, "password": password });
        let raw = self
            .fetch_raw(json_body(self.http.post(url), &body)?)
            .await?;
        let challenge: TwoFactorChallenge = raw.json()?;
        if challenge.requires2fa {
            return Ok(Login::TwoFactor(challenge));
        }
        raw.json().map(Login::Done)
    }

    /// `POST /v1/auth/login/2fa`: finishes a login that answered [`Login::TwoFactor`].
    ///
    /// The reference names this endpoint without its fields, so the body is plain JSON; it
    /// will need the challenge id and the code.
    pub async fn admin_login_2fa(&self, body: &impl Serialize) -> Result<TokenPair> {
        let url = self.url(&["v1", "auth", "login", "2fa"], Query::new())?;
        self.fetch(json_body(self.http.post(url), body)?).await
    }

    /// `GET /v1/public/{tenant}/rounds`: rounds of a date, without signing in.
    pub async fn public_rounds(&self, query: &PublicRoundsQuery) -> Result<Page<PublicRound>> {
        let params = Query::new()
            .with("date", query.date)
            .maybe("marketId", query.market_id.as_ref())
            .maybe("limit", query.limit)
            .maybe("after", query.after.as_ref());
        let url = self.url(&["v1", "public", &self.tenant, "rounds"], params)?;
        self.fetch(self.http.get(url)).await
    }

    /// `GET /v1/public/{tenant}/results/latest`: the latest result of a market on or before a
    /// business date.
    pub async fn latest_result(
        &self,
        market_id: &str,
        before: NaiveDate,
    ) -> Result<Option<PublicRound>> {
        #[derive(Deserialize)]
        struct Latest {
            item: Option<PublicRound>,
        }
        let params = Query::new()
            .with("marketId", market_id)
            .with("before", before);
        let url = self.url(&["v1", "public", &self.tenant, "results", "latest"], params)?;
        Ok(self.fetch::<Latest>(self.http.get(url)).await?.item)
    }

    /// Joins path segments to the base URL, percent-encoding each one.
    pub(crate) fn url(&self, segments: &[&str], query: Query) -> Result<Url> {
        // Url drops "." and "..", which would silently address another endpoint.
        if let Some(bad) = segments.iter().find(|s| matches!(**s, "" | "." | "..")) {
            return Err(Error::Invalid(format!("{bad:?} cannot be used in a path")));
        }
        let mut url = self.base.clone();
        url.set_fragment(None);
        url.set_query(None);
        url.path_segments_mut()
            .map_err(|()| Error::Invalid("base URL cannot have a path".into()))?
            .pop_if_empty()
            .extend(segments);
        if !query.0.is_empty() {
            url.query_pairs_mut().extend_pairs(query.0);
        }
        Ok(url)
    }

    /// Sends a request signed with the partner secret. Without a body, `{}` is signed.
    pub(crate) async fn signed<T: DeserializeOwned>(
        &self,
        secret: &Secret,
        method: Method,
        url: Url,
        body: Option<Value>,
    ) -> Result<T> {
        let canonical = body.as_ref().map(canonical_json);
        let timestamp = unix_now();
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let signature = sign(
            secret,
            timestamp,
            &nonce,
            canonical.as_deref().unwrap_or("{}"),
        );
        let mut request = self
            .http
            .request(method, url)
            .header(header::CONTENT_TYPE, "application/json")
            .header(HEADER_TENANT, &*self.tenant)
            .header(HEADER_TIMESTAMP, timestamp)
            .header(HEADER_NONCE, nonce)
            .header(HEADER_SIGNATURE, signature);
        if let Some(canonical) = canonical {
            request = request.body(canonical);
        }
        self.fetch(request).await
    }

    /// Starts a request with a Bearer token.
    pub(crate) fn bearer(&self, token: &Secret, method: Method, url: Url) -> RequestBuilder {
        self.http.request(method, url).bearer_auth(token.expose())
    }

    pub(crate) async fn fetch<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        self.fetch_raw(request).await?.json()
    }

    pub(crate) async fn fetch_raw(&self, request: RequestBuilder) -> Result<RawResponse> {
        let response = request.send().await?;
        let status = response.status();
        let body = response.bytes().await?.to_vec();
        if !status.is_success() {
            return Err(Error::Api(Box::new(ApiError::from_body(status, &body))));
        }
        Ok(RawResponse { status, body })
    }
}

/// Attaches a JSON body.
pub(crate) fn json_body(
    request: RequestBuilder,
    body: &(impl Serialize + ?Sized),
) -> Result<RequestBuilder> {
    let body = serde_json::to_vec(body).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(request
        .header(header::CONTENT_TYPE, "application/json")
        .body(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(base: &str) -> HuayClient {
        HuayClient::new(base, "t1").unwrap()
    }

    #[test]
    fn urls_keep_the_base_path_and_encode_segments() {
        for base in ["https://x.test/api", "https://x.test/api/"] {
            let url = client(base)
                .url(&["v1", "a/b?c ก%"], Query::new().with("q", "a&b"))
                .unwrap();
            assert_eq!(
                url.as_str(),
                "https://x.test/api/v1/a%2Fb%3Fc%20%E0%B8%81%25?q=a%26b"
            );
        }
    }

    #[test]
    fn segments_that_would_change_the_endpoint_are_refused() {
        for segment in ["", ".", ".."] {
            let url = client("https://x.test").url(&["members", segment], Query::new());
            assert!(matches!(url, Err(Error::Invalid(_))));
        }
    }

    #[test]
    fn business_days_start_at_six_in_bangkok() {
        let at = |s| std::time::UNIX_EPOCH + Duration::from_secs(s);
        // 2026-12-23T23:00:00Z is 06:00 on the 24th in Bangkok.
        let six = 1_798_066_800;
        assert_eq!(business_date(at(six - 1)).to_string(), "2026-12-23");
        assert_eq!(business_date(at(six)).to_string(), "2026-12-24");
    }

    #[test]
    fn bad_settings_are_refused() {
        for (base, tenant) in [
            ("not a url", "t"),
            ("ftp://x.test", "t"),
            ("https://x.test", ""),
            ("https://x.test", "a\nb"),
        ] {
            assert!(matches!(
                HuayClient::new(base, tenant),
                Err(Error::Invalid(_))
            ));
        }
    }
}
