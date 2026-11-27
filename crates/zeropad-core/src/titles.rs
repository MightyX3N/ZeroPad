//! Game name and picture for the "Now playing" screen.
//!
//! The console only reports a title id (e.g. "7952987a") and a package id. The name and cover
//! come from Xbox Live's title hub service.

use crate::auth::XstsToken;
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TitleInfo {
    pub title_id: String,
    pub name: String,
    pub image: Option<String>,
}

/// What the console sends on "/streaming/properties/titleinfo".
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RunningTitle {
    /// Decimal or hex title id as sent (hex without 0x).
    pub title_id: String,
    pub package: String,
    pub focused: bool,
}

pub fn parse_running_title(content: &str) -> Option<RunningTitle> {
    let v: Value = serde_json::from_str(content).ok()?;
    let id = v["titleid"].as_str().map(|s| s.trim_start_matches("0x").to_string())?;
    if id.is_empty() || id == "0" {
        return None;
    }
    Some(RunningTitle {
        title_id: id,
        package: v["titleaumid"].as_str().unwrap_or_default().to_string(),
        focused: v["focused"].as_bool().unwrap_or(true),
    })
}

/// Looks up a title by its hex title id. `base` is normally https://titlehub.xboxlive.com.
pub async fn lookup(base: &str, token: &XstsToken, hex_title_id: &str) -> Result<TitleInfo> {
    let decimal = u32::from_str_radix(hex_title_id, 16).context("bad title id")?;
    let url = format!(
        "{}/users/xuid({})/titles/titleid({})/decoration/image",
        base.trim_end_matches('/'),
        token.xuid,
        decimal
    );
    let res = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .get(url)
        .header("x-xbl-contract-version", "2")
        .header("Accept-Language", "en-US")
        .header("Authorization", token.header())
        .send()
        .await?
        .error_for_status()?;
    let v: Value = res.json().await?;
    let t = &v["titles"][0];
    let name = t["name"].as_str().context("no title name")?.to_string();
    let image = t["displayImage"].as_str().and_then(image_url);
    Ok(TitleInfo { title_id: hex_title_id.to_string(), name, image })
}

/// Title hub gives cover art as plain "http://" (or "//") links. The app only loads https
/// pictures (and Windows' WebView2 blocks http ones), so ask for the same picture over https.
pub fn image_url(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    Some(if let Some(rest) = s.strip_prefix("http://") {
        format!("https://{rest}")
    } else if let Some(rest) = s.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        s.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_art_is_https() {
        assert_eq!(image_url("http://store-images.s-microsoft.com/image/apps.1.2").unwrap(), "https://store-images.s-microsoft.com/image/apps.1.2");
        assert_eq!(image_url("//images-eds.xboxlive.com/x").unwrap(), "https://images-eds.xboxlive.com/x");
        assert_eq!(image_url("https://a/b").unwrap(), "https://a/b");
        assert_eq!(image_url(""), None);
    }

    #[test]
    fn parses_real_titleinfo() {
        // As sent by a real Series X during the protocol test.
        let t = parse_running_title(r#"{"focused":true,"state":4,"titleaumid":"RockstarGamesInc.28872443D20A7_k2ss7vbb13xte!GTAO","titleid":"7952987a"}"#).unwrap();
        assert_eq!(t.title_id, "7952987a");
        assert!(t.focused);
        assert_eq!(u32::from_str_radix(&t.title_id, 16).unwrap(), 2035456122);
    }
}
