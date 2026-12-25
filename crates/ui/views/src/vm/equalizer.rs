//! Equalizer profiles: the built-in curves and the ones the user saved.

/// Built-in curves (dB per band, 32 Hz … 16 kHz), by the key of their name.
pub const EQ_PRESETS: [(&str, [f32; 10]); 6] = [
    ("eq.flat", [0.0; 10]),
    (
        "eq.bass",
        [5.0, 4.5, 3.5, 1.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "eq.treble",
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 2.0, 3.5, 5.0, 6.0],
    ),
    (
        "eq.vocal",
        [-2.0, -2.0, -1.0, 1.0, 3.0, 3.5, 3.0, 1.5, 0.0, -1.0],
    ),
    (
        "eq.rock",
        [4.5, 3.5, 2.0, 0.0, -1.0, -0.5, 1.5, 3.0, 4.0, 4.5],
    ),
    (
        "eq.electronic",
        [5.0, 4.0, 1.0, 0.0, -2.0, 1.0, 0.5, 1.5, 4.0, 5.0],
    ),
];

/// Longest name of a profile, in characters.
const MAX_NAME: usize = 60;

/// A curve saved by the user. The name is what tells profiles apart.
#[derive(Clone, Debug, PartialEq)]
pub struct EqProfile {
    pub name: String,
    pub gains: Vec<f32>,
}

/// The user's profiles, in the order they were made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EqProfiles {
    pub list: Vec<EqProfile>,
    /// The one picked last. The bands may have been moved since.
    pub selected: Option<String>,
}

/// Which profile the bands match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EqMatch {
    /// Index in [`EQ_PRESETS`].
    Preset(usize),
    Own(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqNameProblem {
    Empty,
    Taken,
}

fn same_curve(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl EqProfiles {
    pub fn get(&self, name: &str) -> Option<&EqProfile> {
        self.list.iter().find(|p| p.name == name)
    }

    /// One profile at most. While one of the user's is picked, only that one counts,
    /// also when its bands were moved and happen to match another.
    pub fn matching(&self, gains: &[f32]) -> Option<EqMatch> {
        if let Some(p) = self.picked() {
            return same_curve(&p.gains, gains).then(|| EqMatch::Own(p.name.clone()));
        }
        EQ_PRESETS
            .iter()
            .position(|(_, curve)| same_curve(curve, gains))
            .map(EqMatch::Preset)
            .or_else(|| {
                let own = self.list.iter().find(|p| same_curve(&p.gains, gains));
                own.map(|p| EqMatch::Own(p.name.clone()))
            })
    }

    /// The picked profile whose bands were moved and not saved.
    pub fn changed(&self, gains: &[f32]) -> Option<&EqProfile> {
        self.picked().filter(|_| self.matching(gains).is_none())
    }

    fn picked(&self) -> Option<&EqProfile> {
        self.get(self.selected.as_deref()?)
    }

    /// `renamed` may keep its own name; built-in profiles keep theirs.
    fn checked_name(&self, name: &str, renamed: Option<&str>) -> Result<String, EqNameProblem> {
        let name: String = name.trim().chars().take(MAX_NAME).collect();
        let name = name.trim_end().to_string();
        if name.is_empty() {
            return Err(EqNameProblem::Empty);
        }
        let own = self
            .list
            .iter()
            .filter(|p| Some(p.name.as_str()) != renamed)
            .any(|p| same_name(&p.name, &name));
        let built_in = EQ_PRESETS
            .iter()
            .any(|(key, _)| same_name(&duckify_i18n::t(key), &name));
        if own || built_in {
            return Err(EqNameProblem::Taken);
        }
        Ok(name)
    }

    /// Saves the bands under a new name and picks that profile.
    pub fn add(&mut self, name: &str, gains: Vec<f32>) -> Result<(), EqNameProblem> {
        let name = self.checked_name(name, None)?;
        self.selected = Some(name.clone());
        self.list.push(EqProfile { name, gains });
        Ok(())
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), EqNameProblem> {
        let to = self.checked_name(to, Some(from))?;
        if self.selected.as_deref() == Some(from) {
            self.selected = Some(to.clone());
        }
        if let Some(p) = self.list.iter_mut().find(|p| p.name == from) {
            p.name = to;
        }
        Ok(())
    }

    /// Replaces the bands of a saved profile.
    pub fn set_gains(&mut self, name: &str, gains: Vec<f32>) {
        if let Some(p) = self.list.iter_mut().find(|p| p.name == name) {
            p.gains = gains;
        }
    }

    /// The bands stay as they are; only the saved profile goes.
    pub fn remove(&mut self, name: &str) {
        self.list.retain(|p| p.name != name);
        self.selected.take_if(|s| s == name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(db: f32) -> Vec<f32> {
        vec![db; 10]
    }

    #[test]
    fn saved_profile_is_picked_and_can_be_changed() {
        let mut p = EqProfiles::default();
        assert_eq!(p.matching(&curve(1.0)), None);
        p.add("  Kola ", curve(1.0)).unwrap();
        assert_eq!(p.matching(&curve(1.0)), Some(EqMatch::Own("Kola".into())));
        assert_eq!(p.changed(&curve(1.0)), None);

        assert_eq!(p.changed(&curve(2.0)).unwrap().name, "Kola");
        p.set_gains("Kola", curve(2.0));
        assert_eq!(p.changed(&curve(2.0)), None);
        assert_eq!(p.matching(&curve(2.0)), Some(EqMatch::Own("Kola".into())));
    }

    #[test]
    fn names_are_unique_and_not_empty() {
        let mut p = EqProfiles::default();
        p.add("Šetnja", curve(1.0)).unwrap();
        assert_eq!(p.add(" ", curve(2.0)), Err(EqNameProblem::Empty));
        assert_eq!(p.add("šetnja", curve(2.0)), Err(EqNameProblem::Taken));
        let built_in = duckify_i18n::t("eq.rock");
        assert_eq!(p.add(&built_in, curve(2.0)), Err(EqNameProblem::Taken));
        assert_eq!(p.list.len(), 1);

        p.add(&"a".repeat(500), curve(2.0)).unwrap();
        assert_eq!(p.list[1].name.len(), MAX_NAME);
    }

    #[test]
    fn rename_and_remove_keep_the_choice_right() {
        let mut p = EqProfiles::default();
        p.add("a", curve(1.0)).unwrap();
        p.add("b", curve(2.0)).unwrap();
        assert_eq!(p.rename("b", "A"), Err(EqNameProblem::Taken));
        // Only the case of its own name.
        p.rename("b", "B").unwrap();
        assert_eq!(p.selected.as_deref(), Some("B"));
        p.remove("a");
        assert_eq!(p.selected.as_deref(), Some("B"));
        p.remove("B");
        assert_eq!(p, EqProfiles::default());
    }

    #[test]
    fn only_one_profile_matches() {
        let mut p = EqProfiles::default();
        let (_, flat) = EQ_PRESETS[0];
        p.add("mine", flat.to_vec()).unwrap();
        assert_eq!(p.matching(&flat), Some(EqMatch::Own("mine".into())));
        p.add("loud", curve(3.0)).unwrap();
        assert_eq!(p.matching(&flat), None);
        assert_eq!(p.changed(&flat).unwrap().name, "loud");
        p.selected = None;
        assert_eq!(p.matching(&flat), Some(EqMatch::Preset(0)));
    }
}
