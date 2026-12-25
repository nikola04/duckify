//! Choice of the player on the first start: what is good and bad about each.

use duckify_i18n::t;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerCard {
    /// Spotify Soloist, not the built-in player.
    pub soloist: bool,
    pub name: String,
    pub about: String,
    pub pros: Vec<String>,
    pub cons: Vec<String>,
    /// Label of the button that picks it.
    pub pick: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerChoiceVm {
    pub title: String,
    pub players: [PlayerCard; 2],
    pub note: String,
}

impl PlayerChoiceVm {
    /// `soloist_shaped`: Soloist's audio goes through Duckify here, so the equalizer
    /// works with it.
    pub fn new(soloist_shaped: bool) -> Self {
        let all = |keys: &[&str]| keys.iter().map(|k| t(k)).collect();
        let missing = if soloist_shaped {
            "player_choice.soloist_no_crossfade"
        } else {
            "player_choice.soloist_no_equalizer"
        };
        Self {
            title: t("player_choice.title"),
            players: [
                PlayerCard {
                    soloist: false,
                    name: t("player_choice.built_in"),
                    about: t("player_choice.built_in_about"),
                    pros: all(&[
                        "player_choice.built_in_ready",
                        "player_choice.built_in_sound",
                    ]),
                    cons: all(&[
                        "player_choice.built_in_unofficial",
                        "player_choice.built_in_quality",
                    ]),
                    pick: t("player_choice.built_in_use"),
                },
                PlayerCard {
                    soloist: true,
                    name: t("player_choice.soloist"),
                    about: t("player_choice.soloist_about"),
                    pros: all(&[
                        "player_choice.soloist_official",
                        "player_choice.soloist_quality",
                        "player_choice.soloist_loudness",
                    ]),
                    cons: all(&["player_choice.soloist_setup", missing]),
                    pick: t("player_choice.soloist_use"),
                },
            ],
            note: t("player_choice.note"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_its_words() {
        for shaped in [true, false] {
            let v = PlayerChoiceVm::new(shaped);
            let mut said = vec![v.title, v.note];
            for p in v.players {
                said.extend([p.name, p.about, p.pick]);
                said.extend(p.pros.into_iter().chain(p.cons));
            }
            // A missing translation comes back as its key.
            for s in said {
                assert!(!s.starts_with("player_choice."), "{s}");
            }
        }
    }

    #[test]
    fn soloist_lacks_the_equalizer_only_where_its_audio_is_not_captured() {
        let cons = |shaped| PlayerChoiceVm::new(shaped).players[1].cons.clone();
        assert_ne!(cons(true), cons(false));
    }
}
