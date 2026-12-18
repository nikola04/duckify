//! Omoti: preuzima slike sa Spotify CDN-a i čuva ih na disku.
//!
//! [`CoverStore::local`] odmah vraća putanju ako je slika već na disku; ako nije,
//! pokreće preuzimanje u pozadini i vraća `None` (UI do tada crta gradijent).
//! Kad preuzimanje završi, šalje signal na kanal iz [`CoverStore::new`], pa UI
//! ponovo iscrta prozor.
//!
//! NE radi: ne menja veličinu slika (Spotify već nudi 64/300/640 px, bira se
//! najmanja dovoljna), ne briše stari keš.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, Semaphore};

/// Najviše istovremenih preuzimanja (lista od 500 pesama ne sme da zatrpa mrežu).
const MAX_PARALLEL: usize = 6;

pub struct CoverStore {
    dir: PathBuf,
    client: reqwest::Client,
    rt: Handle,
    limit: Arc<Semaphore>,
    /// URL → putanja za slike za koje znamo da su na disku.
    known: Mutex<HashMap<String, PathBuf>>,
    /// URL-ovi koji se preuzimaju ili nisu uspeli (ne pokušava se ponovo u ovoj sesiji).
    started: Mutex<HashSet<String>>,
    ready: mpsc::UnboundedSender<()>,
}

impl CoverStore {
    /// `dir` je folder keša; `rt` je tokio runtime u kome idu preuzimanja.
    /// Kanal dobija `()` posle svake preuzete slike.
    pub fn new(dir: impl Into<PathBuf>, rt: Handle) -> (Arc<Self>, mpsc::UnboundedReceiver<()>) {
        let (ready, rx) = mpsc::unbounded_channel();
        let store = Arc::new(Self {
            dir: dir.into(),
            client: reqwest::Client::new(),
            rt,
            limit: Arc::new(Semaphore::new(MAX_PARALLEL)),
            known: Mutex::default(),
            started: Mutex::default(),
            ready,
        });
        (store, rx)
    }

    /// Putanja slike na disku, ili `None` dok se ne preuzme.
    pub fn local(self: &Arc<Self>, url: &str) -> Option<PathBuf> {
        if let Some(p) = self.known.lock().ok()?.get(url) {
            return Some(p.clone());
        }
        if self.started.lock().ok()?.contains(url) {
            return None;
        }
        let path = self.dir.join(file_name(url)?);
        if path.is_file() {
            self.known
                .lock()
                .ok()?
                .insert(url.to_string(), path.clone());
            return Some(path);
        }
        self.started.lock().ok()?.insert(url.to_string());
        let (this, url) = (self.clone(), url.to_string());
        self.rt.spawn(async move {
            let Ok(_permit) = this.limit.clone().acquire_owned().await else {
                return;
            };
            match this.download(&url, &path).await {
                Ok(()) => {
                    if let Ok(mut k) = this.known.lock() {
                        k.insert(url, path);
                    }
                    let _ = this.ready.send(());
                }
                Err(e) => tracing::debug!(%url, error = %e, "cover not downloaded"),
            }
        });
        None
    }

    async fn download(&self, url: &str, path: &Path) -> Result<(), String> {
        let bytes = self
            .client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;
        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(|e| e.to_string())?;
        // Prvo privremeni fajl, pa preimenovanje: UI nikad ne vidi pola slike.
        let tmp = path.with_extension("part");
        tokio::fs::write(&tmp, &bytes)
            .await
            .map_err(|e| e.to_string())?;
        tokio::fs::rename(&tmp, path)
            .await
            .map_err(|e| e.to_string())
    }
}

/// Ime fajla iz URL-a: Spotify slike imaju jedinstven ID kao poslednji deo putanje
/// (`https://i.scdn.co/image/ab67…`). Prihvataju se samo bezbedni znakovi.
fn file_name(url: &str) -> Option<String> {
    let last = url.split(['?', '#']).next()?.rsplit('/').next()?;
    if last.is_empty()
        || !last
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(format!("{last}.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_from_spotify_url() {
        assert_eq!(
            file_name("https://i.scdn.co/image/ab67616d00001e02ff9ca10b55ce82ae553c8228")
                .as_deref(),
            Some("ab67616d00001e02ff9ca10b55ce82ae553c8228.jpg")
        );
        assert_eq!(file_name("https://x/y/.."), None);
        assert_eq!(file_name("https://x/a b"), None);
        assert_eq!(file_name("https://x/"), None);
    }

    #[tokio::test]
    async fn cached_file_is_returned_without_download() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("abc123.jpg"), b"x").unwrap();
        let (store, _rx) = CoverStore::new(dir.path(), Handle::current());
        let p = store.local("https://i.scdn.co/image/abc123");
        assert_eq!(p, Some(dir.path().join("abc123.jpg")));
    }
}
