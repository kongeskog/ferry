//! A small blocking HTTP client. All calls happen on worker threads.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use ureq::ResponseExt;

pub const USER_AGENT: &str = concat!("Ferry/", env!("CARGO_PKG_VERSION"), " (podcast downloader)");

/// Some sites only serve their normal HTML (with feed links in it) to browsers.
const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

pub struct Fetched {
    pub status: u16,
    /// Address after following redirects.
    pub final_url: String,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub body: Vec<u8>,
}

impl Default for Http {
    fn default() -> Self {
        Self::new()
    }
}

impl Http {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            // Status codes are handled by the callers (304, 206, 416 matter).
            .http_status_as_error(false)
            .max_redirects(10)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(45)))
            // No overall deadline: episodes can take minutes. A stalled
            // connection is still caught by the per-read timeout.
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build();
        Http {
            agent: config.into(),
        }
    }

    pub fn agent(&self) -> &ureq::Agent {
        &self.agent
    }

    /// GET a document into memory, refusing anything larger than `limit`.
    pub fn fetch(&self, url: &str, headers: &[(&str, &str)], limit: u64) -> Result<Fetched> {
        self.fetch_as(url, headers, limit, false)
    }

    /// Like [`fetch`](Self::fetch) but identifying as a desktop browser.
    pub fn fetch_page(&self, url: &str, limit: u64) -> Result<Fetched> {
        self.fetch_as(url, &[("Accept-Language", "en-US,en;q=0.8")], limit, true)
    }

    fn fetch_as(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: u64,
        as_browser: bool,
    ) -> Result<Fetched> {
        let mut request = self.agent.get(url);
        if as_browser {
            request = request.header("User-Agent", BROWSER_USER_AGENT);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut response = request.call().map_err(|e| friendly(url, e))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let status = response.status().as_u16();
        let final_url = response.get_uri().to_string();
        let content_type = header("content-type");
        let etag = header("etag");
        let last_modified = header("last-modified");
        let body = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .with_context(|| format!("could not read {url}"))?;
        Ok(Fetched {
            status,
            final_url,
            content_type,
            etag,
            last_modified,
            body,
        })
    }

    /// GET that must succeed with a 2xx status.
    pub fn fetch_ok(&self, url: &str, limit: u64) -> Result<Fetched> {
        let fetched = self.fetch(url, &[], limit)?;
        if !(200..300).contains(&fetched.status) {
            bail!("{} answered with HTTP {}", host_of(url), fetched.status);
        }
        Ok(fetched)
    }
}

/// Turn transport errors into something a person can act on.
pub fn friendly(url: &str, err: ureq::Error) -> anyhow::Error {
    let host = host_of(url);
    match err {
        ureq::Error::HostNotFound => {
            anyhow::anyhow!("could not find {host}. Check the address and your connection.")
        }
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            anyhow::anyhow!("could not connect to {host}. Check your internet connection.")
        }
        ureq::Error::Timeout(_) => anyhow::anyhow!("{host} took too long to answer."),
        ureq::Error::BadUri(_) => anyhow::anyhow!("that doesn't look like a web address."),
        other => anyhow::anyhow!("could not reach {host}: {other}"),
    }
}

pub fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        })
        .unwrap_or_else(|| url.to_string())
}
