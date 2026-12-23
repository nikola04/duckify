//! HTTP sloj: mali trait iza kog stoji `reqwest`, da bi testovi radili bez mreže.

use duckify_domain::CatalogError;
use std::future::Future;
use std::time::Duration;

/// HTTP metoda koju adapter koristi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

/// Jedan zahtev ka Web API-ju. `url` je pun URL sa query stringom.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub bearer: String,
    /// JSON telo, ako postoji.
    pub body: Option<String>,
}

impl std::fmt::Debug for HttpRequest {
    // Token se nikad ne loguje.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("bearer", &"***")
            .field("body", &self.body)
            .finish()
    }
}

/// Odgovor servera, bez tumačenja statusa (to radi `mapping`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    /// Vrednost `Retry-After` zaglavlja (u sekundama), ako postoji.
    pub retry_after: Option<Duration>,
    pub body: String,
}

/// Prenos HTTP zahteva. Greška ovde znači da odgovor nije ni stigao
/// (DNS, TLS, prekid veze); statusi 4xx/5xx su običan `HttpResponse`.
pub trait HttpTransport: Send + Sync {
    fn send(
        &self,
        req: HttpRequest,
    ) -> impl Future<Output = Result<HttpResponse, CatalogError>> + Send;
}

/// Pravi prenos preko `reqwest`-a.
#[derive(Clone, Debug)]
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, CatalogError> {
        Self::through(None)
    }

    /// Through this proxy; `None` = the system's, if it has one.
    pub fn through(proxy: Option<reqwest::Proxy>) -> Result<Self, CatalogError> {
        let mut builder = reqwest::Client::builder();
        if let Some(proxy) = proxy {
            builder = builder.proxy(proxy);
        }
        let client = builder
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .user_agent(concat!("duckify/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| CatalogError::Other(format!("HTTP klijent: {e}")))?;
        Ok(Self { client })
    }

    /// Za slučaj da aplikacija već ima podešen `reqwest::Client` (proxy, timeouti).
    pub fn with_client(client: reqwest::Client) -> Self {
        Self { client }
    }
}

impl HttpTransport for ReqwestTransport {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, CatalogError> {
        let method = match req.method {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
            Method::Put => reqwest::Method::PUT,
            Method::Delete => reqwest::Method::DELETE,
        };
        let mut builder = self
            .client
            .request(method, &req.url)
            .bearer_auth(&req.bearer);
        if let Some(body) = req.body {
            builder = builder
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        } else if matches!(req.method, Method::Put | Method::Post | Method::Delete) {
            // Spotify traži Content-Length i za prazna tela.
            builder = builder.header(reqwest::header::CONTENT_LENGTH, "0");
        }
        let resp = builder
            .send()
            .await
            .map_err(|e| CatalogError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_retry_after);
        let body = resp
            .text()
            .await
            .map_err(|e| CatalogError::Network(e.to_string()))?;
        Ok(HttpResponse {
            status,
            retry_after,
            body,
        })
    }
}

/// `Retry-After` kod Spotify-ja je broj sekundi.
pub(crate) fn parse_retry_after(v: &str) -> Option<Duration> {
    v.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_parses_seconds() {
        assert_eq!(parse_retry_after(" 7 "), Some(Duration::from_secs(7)));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), None);
    }
}
