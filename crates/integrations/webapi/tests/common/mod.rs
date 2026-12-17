//! Lažni `AuthProvider` i `HttpTransport` za testove (bez mreže).
#![allow(dead_code)]

use duckify_domain::ports::{AccessToken, AuthProvider, AuthState};
use duckify_domain::{AuthError, CatalogError, UserId, UserProfile};
use duckify_webapi::{HttpRequest, HttpResponse, HttpTransport, Method, WebApiCatalog};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub const BASE: &str = "https://api.spotify.com/v1/";

pub fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

pub struct FakeAuth {
    pub fail: bool,
}

impl AuthProvider for FakeAuth {
    fn state(&self) -> AuthState {
        AuthState::LoggedIn(UserProfile {
            id: UserId::new("nikola"),
            display_name: None,
            premium: true,
        })
    }
    async fn login(&self) -> Result<UserProfile, AuthError> {
        Err(AuthError::Cancelled)
    }
    async fn logout(&self) -> Result<(), AuthError> {
        Ok(())
    }
    async fn access_token(&self) -> Result<AccessToken, AuthError> {
        if self.fail {
            return Err(AuthError::InvalidCredentials);
        }
        Ok(AccessToken {
            value: "test-token".into(),
            expires_at: SystemTime::now() + Duration::from_secs(3600),
        })
    }
}

type Routes = HashMap<(Method, String), VecDeque<HttpResponse>>;

/// Odgovori po (metoda, putanja bez baze i query-ja). Više odgovora za istu
/// rutu se troše redom; poslednji ostaje.
#[derive(Clone, Default)]
pub struct FakeHttp {
    routes: Arc<Mutex<Routes>>,
    pub log: Arc<Mutex<Vec<HttpRequest>>>,
}

pub fn ok(body: impl Into<String>) -> HttpResponse {
    status(200, body)
}

pub fn status(code: u16, body: impl Into<String>) -> HttpResponse {
    HttpResponse {
        status: code,
        retry_after: None,
        body: body.into(),
    }
}

pub fn too_many(secs: u64) -> HttpResponse {
    HttpResponse {
        status: 429,
        retry_after: Some(Duration::from_secs(secs)),
        body: String::new(),
    }
}

impl FakeHttp {
    pub fn route(self, method: Method, path: &str, resp: HttpResponse) -> Self {
        self.routes
            .lock()
            .unwrap()
            .entry((method, path.to_owned()))
            .or_default()
            .push_back(resp);
        self
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.log.lock().unwrap().len()
    }
}

/// Putanja zahteva bez baze i query stringa.
pub fn path_of(req: &HttpRequest) -> String {
    let rest = req.url.strip_prefix(BASE).expect("URL počinje bazom");
    rest.split('?').next().unwrap_or_default().to_owned()
}

/// Dekodirani query parametri.
pub fn query_of(req: &HttpRequest) -> HashMap<String, String> {
    url::Url::parse(&req.url)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

impl HttpTransport for FakeHttp {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, CatalogError> {
        assert_eq!(req.bearer, "test-token");
        let key = (req.method, path_of(&req));
        self.log.lock().unwrap().push(req);
        let mut routes = self.routes.lock().unwrap();
        let queue = routes
            .get_mut(&key)
            .unwrap_or_else(|| panic!("nema rute za {key:?}"));
        let resp = if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue.front().cloned().unwrap()
        };
        if resp.status == 0 {
            return Err(CatalogError::Network("veza prekinuta".into()));
        }
        Ok(resp)
    }
}

/// Status 0 u lažnom prenosu znači mrežnu grešku.
pub fn network_error() -> HttpResponse {
    status(0, "")
}

pub fn catalog(http: &FakeHttp) -> WebApiCatalog<FakeAuth, FakeHttp> {
    WebApiCatalog::with_transport(FakeAuth { fail: false }, http.clone())
}
