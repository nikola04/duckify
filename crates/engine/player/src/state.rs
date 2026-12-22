//! Stanje puštanja (State pattern) kao čista funkcija `transition`.
//!
//! `transition` ne izvršava ništa: vraća novo stanje i listu `Effect`-a koje
//! plejer izvršava. Zato je lako testirati.

use duckify_domain::{OutputError, SourceError, TrackId};
use std::time::Duration;
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PlaybackError {
    #[error("source: {0}")]
    Source(#[from] SourceError),
    #[error("output: {0}")]
    Output(#[from] OutputError),
    #[error("{0}")]
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerState {
    Idle,
    Loading { track: TrackId },
    Playing { track: TrackId, pos: Duration },
    Paused { track: TrackId, pos: Duration },
    Buffering { track: TrackId, pos: Duration },
    Error(PlaybackError),
}

impl PlayerState {
    pub fn track(&self) -> Option<&TrackId> {
        match self {
            Self::Loading { track }
            | Self::Playing { track, .. }
            | Self::Paused { track, .. }
            | Self::Buffering { track, .. } => Some(track),
            Self::Idle | Self::Error(_) => None,
        }
    }

    pub fn position(&self) -> Option<Duration> {
        match self {
            Self::Playing { pos, .. } | Self::Paused { pos, .. } | Self::Buffering { pos, .. } => {
                Some(*pos)
            }
            _ => None,
        }
    }

    /// Da li izlaz treba da dobija zvuk.
    pub fn is_rendering(&self) -> bool {
        matches!(self, Self::Playing { .. } | Self::Buffering { .. })
    }
}

/// Ulaz u mašinu stanja.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Pusti ovu pesmu od početka (izbor iz reda je već urađen).
    Load(TrackId),
    /// Pesma je otvorena i predata mikseru.
    Opened(TrackId),
    OpenFailed(TrackId, PlaybackError),
    /// Otvaranje je odbijeno za celu sesiju; ne preskači kroz red pesama.
    FatalOpenFailed(TrackId, PlaybackError),
    /// Dekodiranje toka je puklo tokom reprodukcije.
    StreamFailed(PlaybackError),
    Pause,
    Resume,
    /// Nastavak dok se pesma još otvara: nazad na čekanje, bez novog otvaranja.
    ResumeLoading,
    Stop,
    Seek(Duration),
    /// Nova pozicija (od izlaza, što korisnik stvarno čuje).
    Progress(Duration),
    /// Mikser je sam prešao na sledeću pesmu (gapless / crossfade).
    Switched(TrackId),
    /// Mikser nema više zvuka.
    Drained,
    Underrun,
}

/// Opis posla za plejer.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Otvori pesmu u pozadini; rezultat se vraća kao `Opened` / `OpenFailed`.
    Open(TrackId),
    PauseOutput,
    ResumeOutput,
    /// Isprazni mikser i izlaz.
    StopOutput,
    SeekOutput(Duration),
    /// Pređi na sledeću pesmu iz reda (prirodni kraj ili greška).
    Advance,
}

/// Čista funkcija prelaza. Ulaz koji nema smisla u stanju se ignoriše.
pub fn transition(s: PlayerState, input: Input) -> (PlayerState, Vec<Effect>) {
    use Input as I;
    use PlayerState as S;

    match (s, input) {
        (_, I::Load(track)) => (
            S::Loading {
                track: track.clone(),
            },
            vec![Effect::Open(track)],
        ),
        (_, I::Stop) => (S::Idle, vec![Effect::StopOutput]),

        (S::Loading { track }, I::Opened(t)) if t == track => (
            S::Playing {
                track,
                pos: Duration::ZERO,
            },
            vec![Effect::ResumeOutput],
        ),
        (S::Loading { track }, I::OpenFailed(t, e)) if t == track => {
            (S::Error(e), vec![Effect::Advance])
        }
        (S::Loading { track }, I::FatalOpenFailed(t, e)) if t == track => {
            (S::Error(e), vec![Effect::StopOutput])
        }
        (S::Playing { .. } | S::Buffering { .. }, I::StreamFailed(e)) => {
            (S::Error(e), vec![Effect::StopOutput])
        }
        // Pauza tokom učitavanja: pesma se otvori pa stoji pauzirana.
        (S::Loading { track }, I::Pause) => (
            S::Paused {
                track,
                pos: Duration::ZERO,
            },
            vec![Effect::PauseOutput],
        ),

        (S::Playing { track, pos } | S::Buffering { track, pos }, I::Pause) => {
            (S::Paused { track, pos }, vec![Effect::PauseOutput])
        }
        (S::Paused { track, pos }, I::Resume) => {
            (S::Playing { track, pos }, vec![Effect::ResumeOutput])
        }
        (S::Paused { track, .. }, I::ResumeLoading) => (S::Loading { track }, vec![]),

        (S::Playing { track, .. }, I::Seek(pos)) => {
            (S::Playing { track, pos }, vec![Effect::SeekOutput(pos)])
        }
        (S::Buffering { track, .. }, I::Seek(pos)) => {
            (S::Buffering { track, pos }, vec![Effect::SeekOutput(pos)])
        }
        (S::Paused { track, .. }, I::Seek(pos)) => {
            (S::Paused { track, pos }, vec![Effect::SeekOutput(pos)])
        }

        (S::Playing { track, .. } | S::Buffering { track, .. }, I::Progress(pos)) => {
            (S::Playing { track, pos }, vec![])
        }
        (S::Playing { track, pos }, I::Underrun) => (S::Buffering { track, pos }, vec![]),

        (S::Playing { .. } | S::Buffering { .. }, I::Switched(track)) => (
            S::Playing {
                track,
                pos: Duration::ZERO,
            },
            vec![],
        ),
        (S::Paused { .. }, I::Switched(track)) => (
            S::Paused {
                track,
                pos: Duration::ZERO,
            },
            vec![],
        ),

        (s @ (S::Playing { .. } | S::Buffering { .. }), I::Drained) => (s, vec![Effect::Advance]),

        (s, _) => (s, vec![]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> TrackId {
        TrackId::new(s)
    }

    #[test]
    fn load_open_play_pause_resume() {
        let (s, e) = transition(PlayerState::Idle, Input::Load(t("a")));
        assert_eq!(s, PlayerState::Loading { track: t("a") });
        assert_eq!(e, vec![Effect::Open(t("a"))]);

        let (s, e) = transition(s, Input::Opened(t("a")));
        assert!(matches!(s, PlayerState::Playing { .. }));
        assert_eq!(e, vec![Effect::ResumeOutput]);

        let (s, e) = transition(s, Input::Pause);
        assert!(matches!(s, PlayerState::Paused { .. }));
        assert_eq!(e, vec![Effect::PauseOutput]);

        let (s, e) = transition(s, Input::Resume);
        assert!(matches!(s, PlayerState::Playing { .. }));
        assert_eq!(e, vec![Effect::ResumeOutput]);
    }

    #[test]
    fn stale_open_result_is_ignored() {
        let s = PlayerState::Loading { track: t("b") };
        let (s2, e) = transition(s.clone(), Input::Opened(t("a")));
        assert_eq!(s2, s);
        assert!(e.is_empty());
    }

    #[test]
    fn open_failure_advances() {
        let err = PlaybackError::Source(SourceError::NotFound);
        let (s, e) = transition(
            PlayerState::Loading { track: t("a") },
            Input::OpenFailed(t("a"), err.clone()),
        );
        assert_eq!(s, PlayerState::Error(err));
        assert_eq!(e, vec![Effect::Advance]);
    }

    #[test]
    fn underrun_then_progress_recovers() {
        let s = PlayerState::Playing {
            track: t("a"),
            pos: Duration::from_secs(1),
        };
        let (s, _) = transition(s, Input::Underrun);
        assert!(matches!(s, PlayerState::Buffering { .. }));
        let (s, _) = transition(s, Input::Progress(Duration::from_secs(2)));
        assert_eq!(
            s,
            PlayerState::Playing {
                track: t("a"),
                pos: Duration::from_secs(2)
            }
        );
    }

    #[test]
    fn drained_advances_and_stop_goes_idle() {
        let s = PlayerState::Playing {
            track: t("a"),
            pos: Duration::ZERO,
        };
        let (s, e) = transition(s, Input::Drained);
        assert_eq!(e, vec![Effect::Advance]);
        let (s, e) = transition(s, Input::Stop);
        assert_eq!(s, PlayerState::Idle);
        assert_eq!(e, vec![Effect::StopOutput]);
    }

    #[test]
    fn resume_in_idle_does_nothing() {
        let (s, e) = transition(PlayerState::Idle, Input::Resume);
        assert_eq!(s, PlayerState::Idle);
        assert!(e.is_empty());
    }
}
