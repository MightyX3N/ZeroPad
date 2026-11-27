//! Remote Play ("gssv") service: console list, sessions and the SDP / ICE exchange.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct Console {
    pub device_name: String,
    pub server_id: String,
    pub power_state: String,
    pub console_type: String,
}

/// How the console should size its video stream. ZeroPad never shows video by default,
/// so `Lowest` is what it normally uses (tested: ~0.3–0.5 Mbit/s instead of ~29 Mbit/s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Lowest,
    Full,
}

#[derive(Clone)]
pub struct GssvClient {
    http: reqwest::Client,
    base: String,
    token: String,
    quality: Quality,
}

/// Parsed answer of an SDP or ICE exchange.
#[derive(Debug, Clone)]
pub struct Exchange {
    /// The decoded `exchangeResponse` JSON, if the console sent one.
    pub parsed: Option<Value>,
    /// The raw answer, for error messages and logs.
    pub raw: String,
}

impl GssvClient {
    pub fn new(base: impl Into<String>, token: impl Into<String>, quality: Quality) -> Self {
        Self {
            http: reqwest::Client::builder().timeout(Duration::from_secs(20)).build().expect("http client"),
            base: base.into().trim_end_matches('/').to_string(),
            token: token.into(),
            quality,
        }
    }

    /// Device info header. Reporting a phone ("android") makes the console choose its smallest stream.
    pub fn device_info(&self) -> String {
        let os = if self.quality == Quality::Lowest { "android" } else { "windows" };
        json!({
            "appInfo": { "env": {
                "clientAppId": "www.xbox.com", "clientAppType": "browser", "clientAppVersion": "21.1.98",
                "clientSdkVersion": "8.5.3", "httpEnvironment": "prod", "sdkInstallId": ""
            }},
            "dev": {
                "hw": { "make": "Microsoft", "model": "unknown", "sdktype": "web" },
                "os": { "name": os, "ver": "22631.2715", "platform": "desktop" },
                "displayInfo": { "dimensions": { "widthInPixels": 1920, "heightInPixels": 1080 }, "pixelDensity": { "dpiX": 2, "dpiY": 2 } },
                "browser": { "browserName": "chrome", "browserVersion": "119.0" }
            }
        })
        .to_string()
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{}", self.base, path))
            .header("Accept", "application/json")
            .header("X-Gssv-Client", "XboxComBrowser")
            .header("X-MS-Device-Info", self.device_info())
            .bearer_auth(&self.token)
    }

    async fn send_json(&self, rb: reqwest::RequestBuilder) -> Result<(u16, String)> {
        let res = rb.send().await?;
        let status = res.status().as_u16();
        let text = res.text().await.unwrap_or_default();
        Ok((status, text))
    }

    pub async fn consoles(&self) -> Result<Vec<Console>> {
        let (status, text) = self.send_json(self.req(reqwest::Method::GET, "/v6/servers/home")).await?;
        if status != 200 {
            bail!("Could not load your consoles (HTTP {status}).");
        }
        let v: Value = serde_json::from_str(&text)?;
        let list = v["results"].as_array().cloned().unwrap_or_default();
        Ok(list.into_iter().filter_map(|c| serde_json::from_value(c).ok()).collect())
    }

    /// Starts a session on a console. Returns the session path, e.g. "/v5/sessions/home/<id>".
    pub async fn play(&self, server_id: &str) -> Result<String> {
        let body = json!({
            "clientSessionId": "", "titleId": "", "systemUpdateGroup": "",
            "settings": {
                "nanoVersion": "V3;WebrtcTransport.dll", "enableOptionalDataCollection": false,
                "enableTextToSpeech": false, "highContrast": 0, "locale": "en-US",
                "useIceConnection": false, "timezoneOffsetMinutes": 120, "sdkType": "web", "osName": "windows"
            },
            "serverId": server_id, "fallbackRegionNames": []
        });
        let (status, text) = self.send_json(self.req(reqwest::Method::POST, "/v5/sessions/home/play").json(&body)).await?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let path = v["sessionPath"].as_str().ok_or_else(|| {
            anyhow!("The Xbox service refused to start a session (HTTP {status}): {}", text.chars().take(300).collect::<String>())
        })?;
        Ok(format!("/{}", path.trim_start_matches('/')))
    }

    /// Current session state, e.g. "Provisioning", "ReadyToConnect", "Provisioned", "Failed".
    pub async fn state(&self, session: &str) -> Result<(String, Value)> {
        let (status, text) = self.send_json(self.req(reqwest::Method::GET, &format!("{session}/state"))).await?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        match v["state"].as_str() {
            Some(s) => Ok((s.to_string(), v)),
            None => bail!("No session state (HTTP {status}): {}", text.chars().take(300).collect::<String>()),
        }
    }

    pub async fn connect(&self, session: &str, user_token: &str) -> Result<()> {
        let (status, text) = self
            .send_json(self.req(reqwest::Method::POST, &format!("{session}/connect")).json(&json!({ "userToken": user_token })))
            .await?;
        if !(200..300).contains(&status) {
            bail!("The console did not accept the sign-in (HTTP {status}): {}", text.chars().take(200).collect::<String>());
        }
        Ok(())
    }

    pub async fn keepalive(&self, session: &str) -> Result<()> {
        self.send_json(self.req(reqwest::Method::POST, &format!("{session}/keepalive")).json(&json!({}))).await?;
        Ok(())
    }

    pub async fn stop(&self, session: &str) -> Result<()> {
        self.send_json(self.req(reqwest::Method::DELETE, session)).await?;
        Ok(())
    }

    /// POSTs to /sdp or /ice and polls until the console has answered.
    ///
    /// The service answers 204 while not ready, or 200 with `exchangeResponse` (a JSON string)
    /// and/or `errorDetails`. An answer with neither is treated as not ready for a few tries,
    /// which the real service does.
    pub async fn exchange(&self, session: &str, what: &str, body: Value) -> Result<Exchange> {
        let path = format!("{session}/{what}");
        let (status, text) = self.send_json(self.req(reqwest::Method::POST, &path).json(&body)).await?;
        if !(200..300).contains(&status) {
            bail!("Sending {what} failed (HTTP {status}): {}", text.chars().take(300).collect::<String>());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut empty = 0;
        while tokio::time::Instant::now() < deadline {
            let (status, text) = self.send_json(self.req(reqwest::Method::GET, &path)).await?;
            if status == 204 {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
            if !(200..300).contains(&status) {
                bail!("The Xbox service answered {what} with an error (HTTP {status}): {}", text.chars().take(300).collect::<String>());
            }
            log::debug!("GET {what} → {status}: {}", text.chars().take(400).collect::<String>());
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if let Some(s) = v["exchangeResponse"].as_str() {
                return Ok(Exchange { parsed: serde_json::from_str(s).ok(), raw: text });
            }
            let has_error = v["errorDetails"]["code"].is_string() || v["errorDetails"]["message"].is_string();
            empty += 1;
            if has_error || empty >= 6 {
                return Ok(Exchange { parsed: None, raw: text });
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        bail!("The Xbox did not answer {what} within 20 seconds.")
    }
}

/// The body of the SDP offer, as xbox.com sends it.
pub fn sdp_offer_body(sdp: &str) -> Value {
    json!({
        "messageType": "offer", "sdp": sdp, "requestId": "1",
        "configuration": {
            "chatConfiguration": {
                "bytesPerSample": 2, "expectedClipDurationMs": 20,
                "format": { "codec": "opus", "container": "webm" }, "numChannels": 1, "sampleFrequencyHz": 24000
            },
            "chat": { "minVersion": 1, "maxVersion": 1 },
            "control": { "minVersion": 1, "maxVersion": 3 },
            "input": { "minVersion": 1, "maxVersion": 9 },
            "message": { "minVersion": 1, "maxVersion": 1 },
            "reliableinput": { "minVersion": 9, "maxVersion": 9 },
            "unreliableinput": { "minVersion": 9, "maxVersion": 9 }
        }
    })
}

pub fn context_err<T>(r: Option<T>, what: &str) -> Result<T> {
    r.context(what.to_string())
}
