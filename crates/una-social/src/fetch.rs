//! Outbound HTTP for URLs people write, guarded against reaching the
//! server's own network: only http(s) on the usual ports, every address a
//! host resolves to must be public, the connection goes to the address that
//! was checked (so DNS can't change between check and connect), each
//! redirect is checked again, and time and size are bounded.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::{Url, header, redirect};

const MAX_REDIRECTS: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(6);
const USER_AGENT: &str = "Mozilla/5.0 (compatible; una-rs link preview)";

pub(crate) struct Fetched {
    pub(crate) url: Url,
    pub(crate) content_type: String,
    pub(crate) body: Vec<u8>,
}

/// Rules for one fetcher. Private networks are allowed only from the
/// configuration file, for tests and closed installations.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Guard {
    pub(crate) allow_private: bool,
}

impl Guard {
    /// GETs `url`, following redirects. Reads at most `max_bytes`; with
    /// `truncate` a longer body is cut there, otherwise it's an error.
    pub(crate) async fn get(
        self,
        url: &Url,
        accept: &str,
        max_bytes: usize,
        truncate: bool,
    ) -> anyhow::Result<Fetched> {
        let mut current = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let addrs = self.check(&current).await?;
            let host = current.host_str().context("no host")?.to_owned();
            let client = reqwest::Client::builder()
                .redirect(redirect::Policy::none())
                .timeout(TIMEOUT)
                .connect_timeout(Duration::from_secs(3))
                .user_agent(USER_AGENT)
                .no_proxy()
                .resolve_to_addrs(&host, &addrs)
                .build()?;
            let mut response = client
                .get(current.clone())
                .header(header::ACCEPT, accept)
                .send()
                .await?;
            if response.status().is_redirection() {
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .context("redirect without a location")?;
                current = current.join(location)?;
                continue;
            }
            if !response.status().is_success() {
                bail!("status {}", response.status());
            }
            if response
                .content_length()
                .is_some_and(|l| l as usize > max_bytes && !truncate)
            {
                bail!("too large");
            }
            let content_type = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|t| t.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                if body.len() + chunk.len() > max_bytes {
                    if !truncate {
                        bail!("too large");
                    }
                    body.extend_from_slice(&chunk[..max_bytes - body.len()]);
                    break;
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(Fetched {
                url: current,
                content_type,
                body,
            });
        }
        bail!("too many redirects")
    }

    /// The addresses to connect to for `url`, all of them public.
    async fn check(self, url: &Url) -> anyhow::Result<Vec<SocketAddr>> {
        if !matches!(url.scheme(), "http" | "https") {
            bail!("unsupported scheme");
        }
        if !url.username().is_empty() || url.password().is_some() {
            bail!("credentials in the URL");
        }
        let port = url.port_or_known_default().context("no port")?;
        if !self.allow_private && !matches!(port, 80 | 443) {
            bail!("unusual port");
        }
        let host = url.host_str().context("no host")?;
        una_kernel::outbound::addrs(host, port, self.allow_private).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_web_urls_on_usual_ports() {
        let guard = Guard::default();
        for url in [
            "file:///etc/passwd",
            "ftp://example.com/",
            "http://user:pw@example.com/",
            "http://example.com:8080/",
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://localhost/",
        ] {
            assert!(
                guard.check(&Url::parse(url).unwrap()).await.is_err(),
                "{url}"
            );
        }
    }
}
