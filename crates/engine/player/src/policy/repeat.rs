//! Režim ponavljanja (zatvoren skup, pa enum).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RepeatMode {
    #[default]
    Off,
    /// Ponavlja ceo kontekst.
    All,
    /// Ponavlja trenutnu pesmu (samo na prirodnom kraju; "Next" ide dalje).
    One,
}

impl RepeatMode {
    /// Off → All → One → Off (za dugme u UI-ju).
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}
