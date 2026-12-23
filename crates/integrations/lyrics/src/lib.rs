//! Song lyrics from LRCLIB (<https://lrclib.net>), a free, open lyrics database
//! with time-synced lines. No account or key is needed.
//!
//! Does NOT: cache (the UI keeps what it fetched this run), talk to Spotify, or
//! send anything about the user: only artist, title, album and length go out.

use serde::Deserialize;
use std::time::Duration;

const BASE: &str = "https://lrclib.net/api/";

/// What a song is looked up by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsQuery {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration: Duration,
}

/// One line of synced lyrics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: Duration,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lyrics {
    /// Lines with the time each one starts.
    Synced(Vec<Line>),
    /// Text without timing.
    Plain(String),
    /// The song has no words.
    Instrumental,
}

impl Lyrics {
    /// Index of the line being sung at `pos` (synced lyrics only).
    pub fn line_at(&self, pos: Duration) -> Option<usize> {
        match self {
            Self::Synced(lines) => lines.iter().rposition(|l| l.at <= pos),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum LyricsError {
    Network(String),
    Server(u16),
    Parse(String),
}

impl std::fmt::Display for LyricsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(e) => write!(f, "network: {e}"),
            Self::Server(s) => write!(f, "server answered {s}"),
            Self::Parse(e) => write!(f, "unreadable answer: {e}"),
        }
    }
}

impl std::error::Error for LyricsError {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl Record {
    fn into_lyrics(self) -> Option<Lyrics> {
        if let Some(lines) = self.synced_lyrics.as_deref().map(parse_lrc) {
            if !lines.is_empty() {
                return Some(Lyrics::Synced(lines));
            }
        }
        match self.plain_lyrics.filter(|p| !p.trim().is_empty()) {
            Some(p) => Some(Lyrics::Plain(p)),
            None if self.instrumental => Some(Lyrics::Instrumental),
            None => None,
        }
    }
}

/// LRCLIB client.
#[derive(Clone)]
pub struct LyricsClient {
    http: reqwest::Client,
}

impl LyricsClient {
    /// `proxy`: `None` = the system's, if it has one.
    pub fn new(proxy: Option<reqwest::Proxy>) -> Self {
        let mut builder = reqwest::Client::builder();
        if let Some(proxy) = proxy {
            builder = builder.proxy(proxy);
        }
        let http = builder
            // LRCLIB asks clients to name themselves.
            .user_agent(concat!("Duckify/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        Self { http }
    }

    /// Lyrics for a song: exact match first, then a search by artist and title.
    /// `Ok(None)` = LRCLIB does not know the song.
    pub async fn fetch(&self, q: &LyricsQuery) -> Result<Option<Lyrics>, LyricsError> {
        let secs = q.duration.as_secs().to_string();
        let mut params = vec![
            ("artist_name", q.artist.clone()),
            ("track_name", q.title.clone()),
            ("duration", secs),
        ];
        if let Some(a) = &q.album {
            params.push(("album_name", a.clone()));
        }
        if let Some(body) = self.get("get", &params).await? {
            let rec: Record =
                serde_json::from_str(&body).map_err(|e| LyricsError::Parse(e.to_string()))?;
            if let Some(l) = rec.into_lyrics() {
                return Ok(Some(l));
            }
        }
        let params = [
            ("artist_name", q.artist.clone()),
            ("track_name", q.title.clone()),
        ];
        let Some(body) = self.get("search", &params).await? else {
            return Ok(None);
        };
        let recs: Vec<Record> =
            serde_json::from_str(&body).map_err(|e| LyricsError::Parse(e.to_string()))?;
        Ok(best_match(recs, q.duration))
    }

    async fn get(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<Option<String>, LyricsError> {
        let url = url::Url::parse_with_params(&format!("{BASE}{path}"), params)
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        tracing::debug!(target: "api", "GET {url}");
        let r = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| LyricsError::Network(e.to_string()))?;
        match r.status().as_u16() {
            404 => Ok(None),
            s if !(200..300).contains(&s) => Err(LyricsError::Server(s)),
            _ => r
                .text()
                .await
                .map(Some)
                .map_err(|e| LyricsError::Network(e.to_string())),
        }
    }
}

/// From search results: the one closest in length (within 5 s) that has words.
fn best_match(recs: Vec<Record>, duration: Duration) -> Option<Lyrics> {
    let target = duration.as_secs_f64();
    let mut recs: Vec<_> = recs
        .into_iter()
        .filter(|r| (r.duration - target).abs() <= 5.0)
        .collect();
    recs.sort_by(|a, b| {
        let key = |r: &Record| (r.synced_lyrics.is_none(), (r.duration - target).abs());
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    recs.into_iter().find_map(Record::into_lyrics)
}

/// Parses LRC: `[mm:ss.xx] text`, several stamps per line allowed; other tags
/// (`[ar:...]`) are skipped. Lines come out sorted by time.
pub fn parse_lrc(src: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for raw in src.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else {
                break;
            };
            match parse_stamp(&stripped[..end]) {
                Some(t) => stamps.push(t),
                None if stamps.is_empty() => {
                    stamps.clear();
                    rest = "";
                    break;
                }
                None => break,
            }
            rest = stripped[end + 1..].trim_start();
        }
        for at in stamps {
            out.push(Line {
                at,
                text: rest.trim().to_string(),
            });
        }
    }
    out.sort_by_key(|l| l.at);
    out
}

fn parse_stamp(s: &str) -> Option<Duration> {
    let (m, rest) = s.split_once(':')?;
    let minutes: u32 = m.trim().parse().ok()?;
    let seconds: f64 = rest.trim().replace(':', ".").parse().ok()?;
    if !(0.0..60.0).contains(&seconds) {
        return None;
    }
    Some(Duration::from_secs(u64::from(minutes) * 60) + Duration::from_secs_f64(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc_with_tags_and_repeats() {
        let src =
            "[ar:Someone]\n[00:12.50] First\n[00:05.00][01:00.00] Chorus\n[00:20.1]\nnot a line";
        let lines = parse_lrc(src);
        let got: Vec<_> = lines
            .iter()
            .map(|l| (l.at.as_millis(), l.text.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (5000, "Chorus"),
                (12500, "First"),
                (20100, ""),
                (60000, "Chorus")
            ]
        );
    }

    #[test]
    fn absurd_time_stamps_are_skipped() {
        assert!(parse_lrc("[18446744073709551615:00.00] x").is_empty());
    }

    #[test]
    fn current_line_follows_position() {
        let l = Lyrics::Synced(parse_lrc("[00:01.00]a\n[00:03.00]b"));
        assert_eq!(l.line_at(Duration::from_millis(500)), None);
        assert_eq!(l.line_at(Duration::from_secs(2)), Some(0));
        assert_eq!(l.line_at(Duration::from_secs(9)), Some(1));
    }

    #[test]
    fn prefers_synced_record_close_in_length() {
        let rec = |d: f64, synced: Option<&str>, plain: Option<&str>| Record {
            duration: d,
            instrumental: false,
            plain_lyrics: plain.map(Into::into),
            synced_lyrics: synced.map(Into::into),
        };
        let recs = vec![
            rec(200.0, None, Some("plain")),
            rec(203.0, Some("[00:01.00]x"), None),
            rec(260.0, Some("[00:01.00]far"), None),
        ];
        let got = best_match(recs, Duration::from_secs(201));
        assert!(matches!(got, Some(Lyrics::Synced(l)) if l[0].text == "x"));
    }
}
