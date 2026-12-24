//! The browser step of the login: opens Spotify's consent page and waits for the
//! answer on a local port (OAuth authorization code + PKCE).
//!
//! `librespot-oauth` has the same flow, but it blocks a thread until an answer comes:
//! it can't be cancelled, never times out, takes any stray connection for the answer
//! and doesn't say when the browser failed to open. Here all of that is handled, and
//! dropping the future frees the port at once.

use crate::events::Events;
use crate::http;
use duckify_domain::ports::{AuthEvent, BrowserPrompt};
use duckify_domain::AuthError;
use librespot_oauth::OAuthToken;
use oauth2::basic::{BasicClient, BasicErrorResponse, BasicErrorResponseType, BasicTokenResponse};
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, CsrfToken, PkceCodeChallenge, RedirectUrl, RefreshToken,
    RequestTokenError, Scope, TokenResponse, TokenUrl,
};
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const AUTH_URL: &str = "https://accounts.spotify.com/authorize";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const REDIRECT_PATH: &str = "/login";

/// How long the user has to finish in the browser (enough to reset a password).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Limit for one request to Spotify.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Browsers open spare connections and send nothing on them.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest request line worth reading.
const MAX_REQUEST_LINE: u64 = 16 * 1024;

pub(crate) struct Login<'a> {
    pub client_id: &'a str,
    pub port: u16,
    pub redirect_uri: &'a str,
    pub scopes: &'a [&'a str],
    /// Second consent of the same login.
    pub second_step: bool,
    /// See [`crate::LibrespotConfig::proxy`]; the browser itself does not use it.
    pub proxy: Option<&'a str>,
}

/// Runs the whole browser login. Dropping the future cancels it.
pub(crate) async fn login(req: &Login<'_>, events: &Events) -> Result<OAuthToken, AuthError> {
    // Without a network the browser would only show its own error page.
    check_online(req.proxy).await?;
    let listener = TcpListener::bind(("127.0.0.1", req.port))
        .await
        .map_err(|e| {
            tracing::warn!(port = req.port, error = %e, "login port not available");
            match e.kind() {
                std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied => {
                    AuthError::PortBusy(req.port)
                }
                _ => AuthError::Other(e.to_string()),
            }
        })?;

    let other = |e: oauth2::url::ParseError| AuthError::Other(e.to_string());
    let client = BasicClient::new(ClientId::new(req.client_id.to_string()))
        .set_auth_uri(AuthUrl::new(AUTH_URL.into()).map_err(other)?)
        .set_token_uri(TokenUrl::new(TOKEN_URL.into()).map_err(other)?)
        .set_redirect_uri(RedirectUrl::new(req.redirect_uri.into()).map_err(other)?);
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let mut auth = client
        .authorize_url(CsrfToken::new_random)
        .add_scopes(req.scopes.iter().map(|s| Scope::new((*s).to_string())))
        .set_pkce_challenge(challenge);
    if !req.second_step {
        // Always show who is signed in on spotify.com, with "Not you?". Otherwise
        // Spotify returns at once and there is no way to pick another account.
        auth = auth.add_extra_param("show_dialog", "true");
    }
    let (url, state) = auth.url();

    let code = tokio::time::timeout(
        ANSWER_TIMEOUT,
        wait_for_code(
            listener,
            state.secret(),
            url.as_str(),
            req.second_step,
            events,
            open_url,
        ),
    )
    .await
    .map_err(|_| AuthError::TimedOut)??;
    events.emit(AuthEvent::BrowserDone);

    let http = http::oauth_client(req.proxy).map_err(|e| AuthError::Other(e.to_string()))?;
    let resp = client
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(verifier)
        .request_async(&http)
        .await
        .map_err(map_exchange)?;
    Ok(to_token(&resp, req.scopes))
}

/// A new token for a saved login.
pub(crate) async fn refresh(
    client_id: &str,
    refresh_token: &str,
    scopes: &[&str],
    proxy: Option<&str>,
) -> Result<OAuthToken, AuthError> {
    let other = |e: String| AuthError::Other(e);
    let client = BasicClient::new(ClientId::new(client_id.to_string()))
        .set_token_uri(TokenUrl::new(TOKEN_URL.into()).map_err(|e| other(e.to_string()))?);
    let http = http::oauth_client(proxy).map_err(|e| other(e.to_string()))?;
    let resp = client
        .exchange_refresh_token(&RefreshToken::new(refresh_token.to_string()))
        .request_async(&http)
        .await
        .map_err(map_refresh)?;
    Ok(to_token(&resp, scopes))
}

/// `scopes`: the ones asked for, when Spotify does not list them.
fn to_token(resp: &BasicTokenResponse, scopes: &[&str]) -> OAuthToken {
    OAuthToken {
        access_token: resp.access_token().secret().clone(),
        refresh_token: resp
            .refresh_token()
            .map(|t| t.secret().clone())
            .unwrap_or_default(),
        expires_at: Instant::now() + resp.expires_in().unwrap_or(Duration::from_secs(3600)),
        token_type: "Bearer".into(),
        scopes: resp.scopes().map_or_else(
            || scopes.iter().map(|s| (*s).to_string()).collect(),
            |s| s.iter().map(|s| s.to_string()).collect(),
        ),
    }
}

/// Any answer from Spotify counts; only a failed connection means "offline".
async fn check_online(proxy: Option<&str>) -> Result<(), AuthError> {
    let r = http::client(proxy)
        .map_err(|e| AuthError::Other(e.to_string()))?
        .head("https://accounts.spotify.com/")
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    match r {
        Err(e) if e.is_connect() || e.is_timeout() => {
            tracing::warn!(error = %e, "Spotify not reachable, browser not opened");
            Err(AuthError::Network(e.to_string()))
        }
        _ => Ok(()),
    }
}

type Opening = Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>;

/// Opens `url` in the default browser; the launcher may block, so it gets a thread.
fn open_url(url: String) -> Opening {
    Box::pin(async move {
        tokio::task::spawn_blocking(move || open::that(url))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)))
    })
}

/// Opens the page and answers the local port until Spotify's redirect arrives.
async fn wait_for_code(
    listener: TcpListener,
    state: &str,
    url: &str,
    second_step: bool,
    events: &Events,
    open: impl Fn(String) -> Opening,
) -> Result<String, AuthError> {
    let prompt = |open_failed| {
        events.emit(AuthEvent::Browser(BrowserPrompt {
            url: url.to_string(),
            open_failed,
            second_step,
        }))
    };
    prompt(false);
    let (tx, mut answers) = mpsc::channel(1);
    let mut opening = Some(open(url.to_string()));
    loop {
        tokio::select! {
            conn = listener.accept() => match conn {
                // Each connection on its own: an idle one must not hold the real answer.
                Ok((stream, _)) => {
                    let (tx, state) = (tx.clone(), state.to_string());
                    tokio::spawn(async move {
                        if let Some(answer) = serve(stream, &state).await {
                            let _ = tx.send(answer).await;
                        }
                    });
                }
                Err(e) => {
                    tracing::warn!(error = %e, "login port: connection failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            Some(answer) = answers.recv() => return answer,
            r = async { opening.as_mut().expect("checked by the guard").await },
                if opening.is_some() =>
            {
                opening = None;
                if let Err(e) = r {
                    tracing::warn!(error = %e, "browser did not open");
                    prompt(true);
                }
            }
            _ = events.reopen.notified() => {
                prompt(false);
                opening = Some(open(url.to_string()));
            }
        }
    }
}

type Answer = Result<String, AuthError>;

/// Answers one local connection; `Some` when it was Spotify's redirect.
async fn serve(stream: TcpStream, state: &str) -> Option<Answer> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    let mut limited = tokio::io::AsyncReadExt::take(&mut stream, MAX_REQUEST_LINE);
    match tokio::time::timeout(READ_TIMEOUT, limited.read_line(&mut line)).await {
        Ok(Ok(n)) if n > 0 => {}
        _ => return None,
    }
    // The rest of the request: closing with unread data would drop the reply.
    let mut header = String::new();
    let _ = tokio::time::timeout(READ_TIMEOUT, async {
        while limited.read_line(&mut header).await.is_ok_and(|n| n > 2) {
            header.clear();
        }
    })
    .await;
    let answer = parse_redirect(line.split_whitespace().nth(1).unwrap_or_default(), state);
    let reply = match &answer {
        Some(Ok(_)) => page("200 OK", "auth.page_done", "auth.page_done_hint"),
        Some(Err(_)) => page("200 OK", "auth.page_failed", "auth.page_failed_hint"),
        None => page("404 Not Found", "auth.page_old", "auth.page_old_hint"),
    };
    let stream = stream.get_mut();
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.shutdown().await;
    answer
}

/// The code (or Spotify's error) from the redirect; `None` for anything else, such as
/// a favicon request or a page left over from an earlier try (another `state`).
fn parse_redirect(target: &str, state: &str) -> Option<Answer> {
    let url = oauth2::url::Url::parse("http://127.0.0.1")
        .ok()?
        .join(target)
        .ok()?;
    if url.path() != REDIRECT_PATH {
        return None;
    }
    let param = |name: &str| {
        url.query_pairs()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if param("state").as_deref() != Some(state) {
        tracing::warn!("login answer from another try ignored");
        return None;
    }
    if let Some(e) = param("error") {
        tracing::warn!(error = %e, "Spotify returned a login error");
        return Some(Err(if e == "access_denied" {
            AuthError::Denied
        } else {
            AuthError::Other(e)
        }));
    }
    param("code").map(Ok)
}

/// Small page shown in the browser, in the UI language.
fn page(status: &str, title: &str, hint: &str) -> String {
    let (title, hint) = (duckify_i18n::t(title), duckify_i18n::t(hint));
    let body = format!(
        "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><title>Duckify</title>\
         <style>:root{{color-scheme:light dark}}body{{font:16px system-ui,sans-serif;\
         display:grid;place-content:center;min-height:90vh;text-align:center}}\
         p{{opacity:.7}}</style><h1>{title}</h1><p>{hint}</p></html>",
        duckify_i18n::lang().code()
    );
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Spotify's refusal means the login is not valid; the rest is the network.
fn map_exchange<E: std::error::Error + 'static>(
    e: RequestTokenError<E, BasicErrorResponse>,
) -> AuthError {
    tracing::warn!(error = %e, "login code not exchanged");
    match e {
        RequestTokenError::ServerResponse(_) => AuthError::InvalidCredentials,
        RequestTokenError::Request(e) => AuthError::Network(e.to_string()),
        other => AuthError::Other(other.to_string()),
    }
}

/// Spotify's refusal means the saved login is no longer valid; anything else (no
/// network, an answer from something in between, trouble on Spotify's side) keeps it.
fn map_refresh<E: std::error::Error + 'static>(
    e: RequestTokenError<E, BasicErrorResponse>,
) -> AuthError {
    match e {
        // `Extension`: not a refusal but `server_error`, `temporarily_unavailable`...
        RequestTokenError::ServerResponse(e)
            if !matches!(e.error(), BasicErrorResponseType::Extension(_)) =>
        {
            tracing::warn!(error = %e, "Spotify rejected the refresh token");
            AuthError::InvalidCredentials
        }
        other => AuthError::Network(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::AsyncReadExt;

    #[test]
    fn redirect_is_read_and_strays_are_ignored() {
        assert_eq!(
            parse_redirect("/login?code=c1&state=s", "s"),
            Some(Ok("c1".into()))
        );
        assert_eq!(
            parse_redirect("/login?error=access_denied&state=s", "s"),
            Some(Err(AuthError::Denied))
        );
        assert_eq!(
            parse_redirect("/login?error=server_error&state=s", "s"),
            Some(Err(AuthError::Other("server_error".into())))
        );
        // An old tab, a forged answer, and what browsers ask for on their own.
        assert_eq!(parse_redirect("/login?code=c1&state=old", "s"), None);
        assert_eq!(parse_redirect("/login?code=c1", "s"), None);
        assert_eq!(parse_redirect("/favicon.ico", "s"), None);
        assert_eq!(parse_redirect("", "s"), None);
    }

    #[test]
    fn refresh_errors_keep_the_login_when_offline() {
        type Error = RequestTokenError<std::io::Error, BasicErrorResponse>;
        let rejected = Error::ServerResponse(BasicErrorResponse::new(
            BasicErrorResponseType::InvalidGrant,
            Some("Refresh token revoked".into()),
            None,
        ));
        assert_eq!(map_refresh(rejected), AuthError::InvalidCredentials);
        let busy = BasicErrorResponseType::Extension("temporarily_unavailable".into());
        for offline in [
            Error::Request(std::io::Error::other("no network")),
            Error::Other("not JSON".into()),
            Error::ServerResponse(BasicErrorResponse::new(busy, None, None)),
        ] {
            assert!(matches!(map_refresh(offline), AuthError::Network(_)));
        }
    }

    /// The whole login goes through the proxy, never around it.
    #[tokio::test]
    async fn login_requests_use_the_proxy() {
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", proxy.local_addr().unwrap());
        let asked = tokio::spawn(async move {
            let mut asked = Vec::new();
            for _ in 0..2 {
                let (stream, _) = proxy.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                asked.push(line.trim_end().to_string());
                let refusal = b"HTTP/1.1 502 Bad Gateway\r\n\r\n";
                stream.get_mut().write_all(refusal).await.unwrap();
            }
            asked
        });
        let online = check_online(Some(&url)).await;
        assert!(matches!(online, Err(AuthError::Network(_))), "{online:?}");
        let token = refresh("id", "saved", &[], Some(&url)).await;
        assert!(matches!(token, Err(AuthError::Network(_))));
        assert_eq!(
            asked.await.unwrap(),
            ["CONNECT accounts.spotify.com:443 HTTP/1.1"; 2]
        );
    }

    fn recorded() -> (Arc<Events>, Arc<Mutex<Vec<AuthEvent>>>) {
        let events = Arc::new(Events::default());
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = log.clone();
        events.set(Arc::new(move |e| sink.lock().unwrap().push(e)));
        (events, log)
    }

    async fn get(addr: std::net::SocketAddr, path: &str) -> String {
        let mut s = TcpStream::connect(addr).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nhost: x\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn idle_and_stray_connections_do_not_end_the_wait() {
        let (events, _) = recorded();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let wait = tokio::spawn(async move {
            wait_for_code(listener, "s", "http://x", false, &events, |_| {
                Box::pin(async { Ok(()) })
            })
            .await
        });
        let _idle = TcpStream::connect(addr).await.unwrap();
        assert!(get(addr, "/favicon.ico").await.starts_with("HTTP/1.1 404"));
        assert!(get(addr, "/login?code=x&state=old")
            .await
            .starts_with("HTTP/1.1 404"));
        assert!(get(addr, "/login?code=good&state=s")
            .await
            .starts_with("HTTP/1.1 200"));
        assert_eq!(wait.await.unwrap(), Ok("good".into()));
    }

    #[tokio::test]
    async fn failed_browser_is_reported_and_can_be_opened_again() {
        let (events, log) = recorded();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let tries = Arc::new(Mutex::new(0));
        let (ev, tr) = (events.clone(), tries.clone());
        let wait = tokio::spawn(async move {
            wait_for_code(listener, "s", "http://x", false, &ev, move |_| {
                let mut n = tr.lock().unwrap();
                *n += 1;
                let first = *n == 1;
                Box::pin(async move {
                    if first {
                        Err(std::io::Error::other("no browser"))
                    } else {
                        Ok(())
                    }
                })
            })
            .await
        });
        let failed = |log: &Mutex<Vec<AuthEvent>>| {
            log.lock()
                .unwrap()
                .iter()
                .map(|e| matches!(e, AuthEvent::Browser(p) if p.open_failed))
                .collect::<Vec<_>>()
        };
        while failed(&log).len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        events.reopen.notify_waiters();
        while failed(&log).len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(failed(&log), [false, true, false]);
        // The same page still works after all that.
        get(addr, "/login?error=access_denied&state=s").await;
        assert_eq!(wait.await.unwrap(), Err(AuthError::Denied));
        assert_eq!(*tries.lock().unwrap(), 2);
    }

    #[tokio::test]
    async fn dropping_the_wait_frees_the_port() {
        let (events, _) = recorded();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancelled = tokio::time::timeout(
            Duration::from_millis(50),
            wait_for_code(listener, "s", "http://x", false, &events, |_| {
                Box::pin(std::future::pending())
            }),
        )
        .await;
        assert!(cancelled.is_err());
        TcpListener::bind(addr).await.expect("port is free again");
    }
}
