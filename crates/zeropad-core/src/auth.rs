//! Microsoft / Xbox sign-in.
//!
//! Device-code sign-in (the user enters a code at microsoft.com/link), then the Xbox token
//! chain: user token → XSTS user token → XSTS tokens per service → Remote Play ("xhome") token.
//! Ported from xal-node's MSAL flow (MIT, Jim Kroon).

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

/// Public client id of the Xbox app, as used by xbox.com and xal-node.
pub const CLIENT_ID: &str = "1f907974-e22b-4810-a9de-d9647380c97e";
const SCOPE: &str = "xboxlive.signin openid profile offline_access";

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserToken {
    access_token: String,
    refresh_token: String,
    /// Unix seconds.
    expires_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct StoredTokens {
    user: Option<UserToken>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceCode {
    pub user_code: String,
    pub device_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum AuthState {
    SignedOut,
    Waiting { code: String, url: String },
    SignedIn { gamertag: String },
}

#[derive(Debug, Clone)]
pub struct XstsToken {
    pub token: String,
    pub user_hash: String,
    pub gamertag: String,
    pub xuid: String,
    pub expires_at: u64,
}

impl XstsToken {
    fn from_json(v: &Value) -> Result<Self> {
        let token = v["Token"].as_str().context("XSTS answer without Token")?.to_string();
        let xui = &v["DisplayClaims"]["xui"][0];
        let expires_at = v["NotAfter"].as_str().and_then(parse_iso8601).unwrap_or(now() + 3600);
        Ok(Self {
            token,
            user_hash: xui["uhs"].as_str().unwrap_or_default().to_string(),
            gamertag: xui["gtg"].as_str().unwrap_or_default().to_string(),
            xuid: xui["xid"].as_str().unwrap_or_default().to_string(),
            expires_at,
        })
    }
    /// `XBL3.0 x=<userhash>;<token>` header for Xbox Live services.
    pub fn header(&self) -> String {
        format!("XBL3.0 x={};{}", self.user_hash, self.token)
    }
}

/// Parses "2026-11-28T03:12:44.1234567Z" into unix seconds (UTC only, which is what Xbox sends).
fn parse_iso8601(s: &str) -> Option<u64> {
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let time = time.trim_end_matches('Z');
    let mut t = time.split(':');
    let (hh, mm) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let ss = t.next()?.split('.').next()?.parse::<i64>().ok()?;
    // Days from civil (Howard Hinnant's algorithm).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some((days * 86400 + hh * 3600 + mm * 60 + ss) as u64)
}

/// The Remote Play service token for home consoles.
#[derive(Debug, Clone)]
pub struct StreamToken {
    pub token: String,
    pub base_uri: String,
    pub expires_at: u64,
}

struct Cache {
    user_xsts: Option<XstsToken>,
    gssv: Option<XstsToken>,
    web: Option<XstsToken>,
    stream: Option<StreamToken>,
}

/// One signed-in Microsoft account, with its tokens saved to a file.
pub struct Account {
    path: PathBuf,
    http: reqwest::Client,
    stored: Mutex<StoredTokens>,
    cache: Mutex<Cache>,
    /// Developer/test mode: talk to a mock Remote Play service and skip Microsoft sign-in.
    mock_base: Option<String>,
}

impl Account {
    pub fn load(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        let stored = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<StoredTokens>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            http: reqwest::Client::builder().timeout(Duration::from_secs(20)).build().expect("http client"),
            stored: Mutex::new(stored),
            cache: Mutex::new(Cache { user_xsts: None, gssv: None, web: None, stream: None }),
            mock_base: std::env::var("ZEROPAD_MOCK").ok().filter(|s| !s.is_empty()),
        }
    }

    pub fn is_mock(&self) -> bool {
        self.mock_base.is_some()
    }

    /// Address of Xbox Live's title service (the mock Xbox in test mode).
    pub fn titlehub_base(&self) -> String {
        self.mock_base.clone().unwrap_or_else(|| "https://titlehub.xboxlive.com".into())
    }

    pub async fn has_saved_sign_in(&self) -> bool {
        self.mock_base.is_some() || self.stored.lock().await.user.is_some()
    }

    async fn save(&self) -> Result<()> {
        let stored = self.stored.lock().await.clone();
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&self.path, serde_json::to_string_pretty(&stored)?)
            .with_context(|| format!("saving sign-in to {}", self.path.display()))?;
        Ok(())
    }

    pub async fn sign_out(&self) -> Result<()> {
        *self.stored.lock().await = StoredTokens::default();
        *self.cache.lock().await = Cache { user_xsts: None, gssv: None, web: None, stream: None };
        let _ = std::fs::remove_file(&self.path);
        Ok(())
    }

    /// Step 1 of sign-in: get a code for the user to enter at microsoft.com/link.
    pub async fn start_device_code(&self) -> Result<DeviceCode> {
        let res: Value = self
            .http
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode")
            .form(&[("client_id", CLIENT_ID), ("scope", SCOPE)])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(DeviceCode {
            user_code: res["user_code"].as_str().context("no user_code")?.to_string(),
            device_code: res["device_code"].as_str().context("no device_code")?.to_string(),
            verification_uri: res["verification_uri"].as_str().unwrap_or("https://www.microsoft.com/link").to_string(),
            expires_in: res["expires_in"].as_u64().unwrap_or(900),
            interval: res["interval"].as_u64().unwrap_or(5),
        })
    }

    /// Step 2: wait until the user has entered the code. Returns the gamertag.
    pub async fn finish_device_code(&self, code: &DeviceCode) -> Result<String> {
        let deadline = now() + code.expires_in;
        loop {
            if now() > deadline {
                bail!("The sign-in code expired. Start sign-in again.");
            }
            tokio::time::sleep(Duration::from_secs(code.interval.max(1))).await;
            let res = self
                .http
                .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
                .form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", CLIENT_ID),
                    ("device_code", code.device_code.as_str()),
                ])
                .send()
                .await?;
            let status = res.status();
            let body: Value = res.json().await.unwrap_or(Value::Null);
            if status.is_success() {
                self.store_user_token(&body).await?;
                let gt = self.gamertag().await.unwrap_or_default();
                return Ok(gt);
            }
            match body["error"].as_str() {
                Some("authorization_pending") | Some("slow_down") => continue,
                Some(other) => bail!("Sign-in failed: {other}"),
                None => bail!("Sign-in failed (HTTP {status})"),
            }
        }
    }

    async fn store_user_token(&self, body: &Value) -> Result<()> {
        let access_token = body["access_token"].as_str().context("no access_token")?.to_string();
        let refresh_token = body["refresh_token"].as_str().context("no refresh_token")?.to_string();
        let expires_in = body["expires_in"].as_u64().unwrap_or(3600);
        self.stored.lock().await.user = Some(UserToken { access_token, refresh_token, expires_at: now() + expires_in });
        *self.cache.lock().await = Cache { user_xsts: None, gssv: None, web: None, stream: None };
        self.save().await
    }

    async fn user_access_token(&self) -> Result<String> {
        let user = self.stored.lock().await.user.clone().ok_or_else(|| anyhow!("Not signed in"))?;
        if user.expires_at > now() + 60 {
            return Ok(user.access_token);
        }
        let res = self
            .http
            .post("https://login.microsoftonline.com/consumers/oauth2/v2.0/token")
            .form(&[
                ("client_id", CLIENT_ID),
                ("grant_type", "refresh_token"),
                ("refresh_token", user.refresh_token.as_str()),
                ("scope", SCOPE),
            ])
            .send()
            .await?;
        if !res.status().is_success() {
            bail!("Your sign-in has expired. Please sign in again.");
        }
        let body: Value = res.json().await?;
        self.store_user_token(&body).await?;
        Ok(body["access_token"].as_str().unwrap_or_default().to_string())
    }

    async fn xbl_post(&self, url: &str, payload: Value) -> Result<Value> {
        let res = self
            .http
            .post(url)
            .header("x-xbl-contract-version", "1")
            .header("Cache-Control", "no-cache")
            .header("Origin", "https://www.xbox.com")
            .header("Referer", "https://www.xbox.com/")
            .json(&payload)
            .send()
            .await?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            // 401 with XErr 2148916233 = no Xbox profile; 2148916238 = child account, etc.
            let xerr = body["XErr"].as_u64().map(|x| format!(" (XErr {x})")).unwrap_or_default();
            bail!("Xbox sign-in step failed: HTTP {status}{xerr}");
        }
        Ok(body)
    }

    async fn user_xsts(&self) -> Result<XstsToken> {
        if let Some(t) = &self.cache.lock().await.user_xsts {
            if t.expires_at > now() + 60 {
                return Ok(t.clone());
            }
        }
        let access = self.user_access_token().await?;
        let body = self
            .xbl_post(
                "https://user.auth.xboxlive.com/user/authenticate",
                json!({
                    "Properties": { "AuthMethod": "RPS", "RpsTicket": format!("d={access}"), "SiteName": "user.auth.xboxlive.com" },
                    "RelyingParty": "http://auth.xboxlive.com",
                    "TokenType": "JWT"
                }),
            )
            .await?;
        let t = XstsToken::from_json(&body)?;
        self.cache.lock().await.user_xsts = Some(t.clone());
        Ok(t)
    }

    async fn authorize(&self, relying_party: &str) -> Result<XstsToken> {
        let user = self.user_xsts().await?;
        let body = self
            .xbl_post(
                "https://xsts.auth.xboxlive.com/xsts/authorize",
                json!({
                    "Properties": { "SandboxId": "RETAIL", "UserTokens": [user.token] },
                    "RelyingParty": relying_party,
                    "TokenType": "JWT"
                }),
            )
            .await?;
        XstsToken::from_json(&body)
    }

    /// Token for Xbox Live web services (game names and pictures).
    pub async fn web_token(&self) -> Result<XstsToken> {
        if self.mock_base.is_some() {
            return Ok(XstsToken { token: "mock".into(), user_hash: "0".into(), gamertag: "Mock player".into(), xuid: "1".into(), expires_at: now() + 3600 });
        }
        if let Some(t) = &self.cache.lock().await.web {
            if t.expires_at > now() + 60 {
                return Ok(t.clone());
            }
        }
        let t = self.authorize("http://xboxlive.com").await?;
        self.cache.lock().await.web = Some(t.clone());
        Ok(t)
    }

    async fn gssv_token(&self) -> Result<XstsToken> {
        if let Some(t) = &self.cache.lock().await.gssv {
            if t.expires_at > now() + 60 {
                return Ok(t.clone());
            }
        }
        let t = self.authorize("http://gssv.xboxlive.com/").await?;
        self.cache.lock().await.gssv = Some(t.clone());
        Ok(t)
    }

    pub async fn gamertag(&self) -> Result<String> {
        if self.mock_base.is_some() {
            return Ok("Mock player".into());
        }
        Ok(self.gssv_token().await?.gamertag)
    }

    /// The Remote Play ("xhome") service token and the service address for this account.
    pub async fn stream_token(&self) -> Result<StreamToken> {
        if let Some(base) = &self.mock_base {
            return Ok(StreamToken { token: "mock-token".into(), base_uri: base.clone(), expires_at: now() + 3600 });
        }
        if let Some(t) = &self.cache.lock().await.stream {
            if t.expires_at > now() + 60 {
                return Ok(t.clone());
            }
        }
        let gssv = self.gssv_token().await?;
        let res = self
            .http
            .post("https://xhome.gssv-play-prod.xboxlive.com/v2/login/user")
            .header("x-gssv-client", "XboxComBrowser")
            .header("Cache-Control", "no-store, must-revalidate, no-cache")
            .json(&json!({ "token": gssv.token, "offeringId": "xhome" }))
            .send()
            .await?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            bail!("This account could not get Remote Play access (HTTP {status}).");
        }
        let token = body["gsToken"].as_str().context("no gsToken")?.to_string();
        let duration = body["durationInSeconds"].as_u64().unwrap_or(3600);
        let regions = body["offeringSettings"]["regions"].as_array().cloned().unwrap_or_default();
        let base_uri = regions
            .iter()
            .find(|r| r["isDefault"].as_bool() == Some(true))
            .or_else(|| regions.first())
            .and_then(|r| r["baseUri"].as_str())
            .context("no Remote Play region")?
            .to_string();
        let t = StreamToken { token, base_uri, expires_at: now() + duration };
        self.cache.lock().await.stream = Some(t.clone());
        Ok(t)
    }

    /// One-time token the console asks for before it accepts a session ("ReadyToConnect").
    pub async fn console_transfer_token(&self) -> Result<String> {
        if self.mock_base.is_some() {
            return Ok("mock-lpt".into());
        }
        // Make sure the refresh token is current first.
        self.user_access_token().await?;
        let refresh = self.stored.lock().await.user.clone().context("Not signed in")?.refresh_token;
        let res = self
            .http
            .post("https://login.live.com/oauth20_token.srf")
            .form(&[
                ("client_id", CLIENT_ID),
                ("scope", "service::http://Passport.NET/purpose::PURPOSE_XBOX_CLOUD_CONSOLE_TRANSFER_TOKEN"),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh.as_str()),
            ])
            .send()
            .await?
            .error_for_status()
            .context("console sign-in token")?;
        let body: Value = res.json().await?;
        Ok(body["access_token"].as_str().context("no console token")?.to_string())
    }

    pub async fn state(&self) -> AuthState {
        if self.mock_base.is_some() {
            return AuthState::SignedIn { gamertag: "Mock player".into() };
        }
        if self.stored.lock().await.user.is_none() {
            return AuthState::SignedOut;
        }
        match self.gamertag().await {
            Ok(gamertag) => AuthState::SignedIn { gamertag },
            Err(_) => AuthState::SignedOut,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601() {
        assert_eq!(parse_iso8601("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso8601("2026-11-28T03:12:44.1234567Z"), Some(1795835564));
    }

    #[test]
    fn xsts_parse() {
        let v = json!({"Token":"abc","NotAfter":"2026-11-28T03:12:44Z","DisplayClaims":{"xui":[{"uhs":"123","gtg":"Player","xid":"2535"}]}});
        let t = XstsToken::from_json(&v).unwrap();
        assert_eq!(t.header(), "XBL3.0 x=123;abc");
        assert_eq!(t.gamertag, "Player");
        assert_eq!(t.xuid, "2535");
    }
}
