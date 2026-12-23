//! Soloist's local WebSocket API: our commands to JSON, its events to `RemoteEvent`.
//! <https://developer.spotify.com/documentation/soloist/reference/websocket-api>

use duckify_domain::ports::{RemoteCommand, RemoteEvent, RemoteStatus};
use duckify_domain::{AudioQuality, QualityTier, SourceError, TrackId};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn track_uri(id: &TrackId) -> String {
    format!("spotify:track:{id}")
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// What the messages of one connection add up to.
#[derive(Default)]
pub(crate) struct Protocol {
    pub(crate) logged_in: bool,
    /// Whether this computer is the account's active device.
    active: Option<bool>,
    /// Commands sent and not answered. Answers carry no ID; they keep the order,
    /// except for `seek`, which is answered once the player has done it.
    waiting: VecDeque<&'static str>,
}

impl Protocol {
    pub(crate) fn encode(&mut self, command: &RemoteCommand) -> Vec<Value> {
        let mut out = Vec::new();
        if matches!(command, RemoteCommand::Play(_) | RemoteCommand::Resume)
            && self.active == Some(false)
        {
            out.push(self.control("activate", json!({})));
        }
        out.push(match command {
            RemoteCommand::Play(id) => self.control("play", json!({ "uri": track_uri(id) })),
            RemoteCommand::Resume => self.control("play", json!({})),
            RemoteCommand::Pause => self.control("pause", json!({})),
            RemoteCommand::Seek(p) => self.control("seek", json!({ "position_ms": millis(*p) })),
            RemoteCommand::SetVolume(v) => self.control(
                "set_volume",
                json!({ "volume": (v.clamp(0.0, 1.0) * 100.0).round() as u8 }),
            ),
            RemoteCommand::Enqueue(id) => {
                self.control("add_to_queue", json!({ "uri": track_uri(id) }))
            }
            RemoteCommand::SkipNext => self.control("skip_next", json!({})),
        });
        out
    }

    fn control(&mut self, name: &'static str, mut body: Value) -> Value {
        self.waiting.push_back(name);
        body["type"] = "command".into();
        body["command"] = name.into();
        body
    }

    /// `get_state` and the like: answered with their own event, not a result.
    pub(crate) fn query(name: &str) -> Value {
        json!({ "type": "command", "command": name })
    }

    /// Answers to what was sent on the old connection will not come.
    pub(crate) fn reconnected(&mut self) {
        self.waiting.clear();
    }

    pub(crate) fn decode(&mut self, message: &Value, out: &mut Vec<RemoteEvent>) {
        match message["type"].as_str().unwrap_or_default() {
            "auth_state" => {
                self.logged_in = message["logged_in"].as_bool().unwrap_or(false);
                self.activity(message, out);
            }
            "device_changed" => self.activity(message, out),
            "playback_state" => {
                self.activity(message, out);
                // Without being active these describe another device.
                if self.here() {
                    track(&message["item"], out);
                    quality(&message["audio_quality"], out);
                    position(&message["position"], out);
                    status(message, out);
                }
                volume(message, out);
            }
            "track_changed" if self.here() => track(&message["item"], out),
            "playback_changed" if self.here() => status(message, out),
            "position_sync" if self.here() => position(&message["position"], out),
            "queue_changed" if self.here() => waiting(message, out),
            "volume_changed" => volume(message, out),
            "command_result" => {
                let name = message["command"].as_str().unwrap_or_default();
                if let Some(i) = self.waiting.iter().position(|c| *c == name) {
                    self.waiting.remove(i);
                }
                if name == "add_to_queue" {
                    out.push(RemoteEvent::Enqueued);
                }
            }
            "error" => {
                let text = message["message"].as_str().unwrap_or("unknown error");
                let seek = text.contains("seek");
                let failed = self.waiting.iter().position(|c| (*c == "seek") == seek);
                let command = failed
                    .and_then(|i| self.waiting.remove(i))
                    .unwrap_or_default();
                tracing::warn!(command, error = text, "Soloist refused a command");
                match command {
                    "play" | "skip_next" => out.push(RemoteEvent::PlayFailed(
                        if text.contains("authentication") {
                            SourceError::NotAuthenticated
                        } else {
                            SourceError::Other(format!("Soloist: {text}"))
                        },
                    )),
                    "add_to_queue" => out.push(RemoteEvent::EnqueueFailed),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn here(&self) -> bool {
        self.active != Some(false)
    }

    fn activity(&mut self, message: &Value, out: &mut Vec<RemoteEvent>) {
        let Some(active) = message["is_active"].as_bool() else {
            return;
        };
        if self.active == Some(true) && !active {
            out.push(RemoteEvent::Inactive);
        }
        self.active = Some(active);
    }
}

fn track(item: &Value, out: &mut Vec<RemoteEvent>) {
    let id = item["uri"]
        .as_str()
        .and_then(|u| u.strip_prefix("spotify:track:"));
    if let Some(id) = id {
        out.push(RemoteEvent::Track {
            id: TrackId::new(id),
            duration: item["decorations"]["playback"]["duration_ms"]
                .as_u64()
                .filter(|ms| *ms > 0)
                .map(Duration::from_millis),
        });
    }
}

/// Sent by Soloist 2.1 and later: the tier, and for lossless also the bit depth.
fn quality(q: &Value, out: &mut Vec<RemoteEvent>) {
    let Some(tier) = q["tier"].as_str() else {
        return;
    };
    out.push(RemoteEvent::Quality(match tier {
        "low" => Some(AudioQuality::Tier(QualityTier::Low)),
        "normal" => Some(AudioQuality::Tier(QualityTier::Normal)),
        "high" => Some(AudioQuality::Tier(QualityTier::High)),
        "very_high" => Some(AudioQuality::Tier(QualityTier::VeryHigh)),
        "lossless" => Some(AudioQuality::Lossless {
            bit_depth: q["source_bit_depth"]
                .as_u64()
                .and_then(|b| u8::try_from(b).ok()),
        }),
        _ => None,
    }));
}

/// What was put in the queue, and apart from it the suggestions that come after.
fn waiting(message: &Value, out: &mut Vec<RemoteEvent>) {
    let Some(upcoming) = message["upcoming"].as_array() else {
        return;
    };
    let from = |source: &str| -> Vec<TrackId> {
        upcoming
            .iter()
            .filter(|e| e["source"] == source)
            .filter_map(|e| e["item"]["uri"].as_str()?.strip_prefix("spotify:track:"))
            .map(TrackId::new)
            .collect()
    };
    out.push(RemoteEvent::Waiting(from("queue")));
    let suggestions = from("autoplay");
    if !suggestions.is_empty() {
        out.push(RemoteEvent::Suggestions(suggestions));
    }
}

fn status(message: &Value, out: &mut Vec<RemoteEvent>) {
    let status = match message["status"].as_str() {
        Some("playing") => RemoteStatus::Playing,
        Some("paused") => RemoteStatus::Paused,
        Some("buffering") => RemoteStatus::Buffering,
        Some("idle") => RemoteStatus::Idle,
        _ => return,
    };
    out.push(RemoteEvent::Status(status));
}

fn volume(message: &Value, out: &mut Vec<RemoteEvent>) {
    if let Some(v) = message["volume"].as_u64() {
        out.push(RemoteEvent::Volume(v.min(100) as f32 / 100.0));
    }
}

/// The position holds for `timestamp_ms` (wall clock) and moves with `speed`.
fn position(p: &Value, out: &mut Vec<RemoteEvent>) {
    let Some(ms) = p["position_ms"].as_u64() else {
        return;
    };
    let speed = p["speed"].as_f64().unwrap_or(0.0).clamp(0.0, 4.0);
    let since = p["timestamp_ms"].as_u64().filter(|t| *t > 0).map(|t| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, millis);
        now.saturating_sub(t)
    });
    let ms = ms + (since.unwrap_or(0) as f64 * speed) as u64;
    out.push(RemoteEvent::Position(Duration::from_millis(ms)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(p: &mut Protocol, m: Value) -> Vec<RemoteEvent> {
        let mut out = Vec::new();
        p.decode(&m, &mut out);
        out
    }

    #[test]
    fn commands_follow_the_documented_shape() {
        let mut p = Protocol::default();
        assert_eq!(
            p.encode(&RemoteCommand::Play(TrackId::new("abc"))),
            [json!({"type":"command","command":"play","uri":"spotify:track:abc"})]
        );
        assert_eq!(
            p.encode(&RemoteCommand::SetVolume(0.505)),
            [json!({"type":"command","command":"set_volume","volume":51})]
        );
        assert_eq!(
            p.encode(&RemoteCommand::Seek(Duration::from_secs(30))),
            [json!({"type":"command","command":"seek","position_ms":30000})]
        );
    }

    #[test]
    fn state_gives_track_position_status_and_volume() {
        let mut p = Protocol::default();
        let events = decode(
            &mut p,
            json!({"type":"playback_state","status":"paused","is_active":true,"volume":40,
                "item":{"uri":"spotify:track:abc","entity_type":"track",
                    "decorations":{"playback":{"duration_ms":1000}}},
                "position":{"position_ms":500,"timestamp_ms":1,"speed":0.0}}),
        );
        assert_eq!(
            events,
            [
                RemoteEvent::Track {
                    id: TrackId::new("abc"),
                    duration: Some(Duration::from_secs(1))
                },
                RemoteEvent::Position(Duration::from_millis(500)),
                RemoteEvent::Status(RemoteStatus::Paused),
                RemoteEvent::Volume(0.4),
            ]
        );
    }

    #[test]
    fn quality_is_what_soloist_reports() {
        let mut p = Protocol::default();
        let mut of = |quality: Value| {
            let m = json!({"type":"playback_state","is_active":true,"audio_quality":quality});
            decode(&mut p, m)
        };
        assert_eq!(
            of(json!({"tier":"very_high","source_bit_depth":null})),
            [RemoteEvent::Quality(Some(AudioQuality::Tier(
                QualityTier::VeryHigh
            )))]
        );
        assert_eq!(
            of(json!({"tier":"lossless","source_bit_depth":24})),
            [RemoteEvent::Quality(Some(AudioQuality::Lossless {
                bit_depth: Some(24)
            }))]
        );
        assert_eq!(of(json!({"tier":"unknown"})), [RemoteEvent::Quality(None)]);
        assert!(of(Value::Null).is_empty());
    }

    #[test]
    fn waiting_tracks_and_suggestions_are_told_apart() {
        let mut p = Protocol::default();
        let entry = |source: &str, id: &str| {
            json!({"uid":"q0","source":source,
                "item":{"uri":format!("spotify:track:{id}"),"entity_type":"track"}})
        };
        let m = json!({"type":"queue_changed","previous":[entry("queue", "z")],
            "upcoming":[entry("queue", "a"), entry("queue", "b"), entry("autoplay", "c")]});
        assert_eq!(
            decode(&mut p, m),
            [
                RemoteEvent::Waiting(vec![TrackId::new("a"), TrackId::new("b")]),
                RemoteEvent::Suggestions(vec![TrackId::new("c")]),
            ]
        );
    }

    #[test]
    fn another_devices_playback_is_not_ours() {
        let mut p = Protocol::default();
        decode(&mut p, json!({"type":"device_changed","is_active":true}));
        assert_eq!(
            decode(&mut p, json!({"type":"device_changed","is_active":false})),
            [RemoteEvent::Inactive]
        );
        assert!(decode(
            &mut p,
            json!({"type":"playback_changed","status":"playing"})
        )
        .is_empty());
        // Playing here again takes the account's playback back first.
        let sent = p.encode(&RemoteCommand::Play(TrackId::new("a")));
        assert_eq!(sent[0]["command"], "activate");
        assert_eq!(sent[1]["command"], "play");
        let sent = p.encode(&RemoteCommand::Resume);
        assert_eq!(sent[0]["command"], "activate");
        assert_eq!(sent[1]["command"], "play");
    }

    #[test]
    fn errors_belong_to_the_oldest_unanswered_command() {
        let mut p = Protocol::default();
        p.encode(&RemoteCommand::Seek(Duration::ZERO));
        p.encode(&RemoteCommand::SetVolume(1.0));
        p.encode(&RemoteCommand::Play(TrackId::new("a")));
        p.encode(&RemoteCommand::Enqueue(TrackId::new("b")));
        let ok = json!({"type":"command_result","command":"set_volume"});
        assert!(decode(&mut p, ok).is_empty());
        let e = decode(&mut p, json!({"type":"error","message":"no such track"}));
        assert!(matches!(
            e[..],
            [RemoteEvent::PlayFailed(SourceError::Other(_))]
        ));
        let e = decode(&mut p, json!({"type":"error","message":"no"}));
        assert_eq!(e, [RemoteEvent::EnqueueFailed]);
    }
}
