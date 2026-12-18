//! UI translations: every user-facing string comes from `locales/<lang>.toml`.
//!
//! - [`t`] returns the text for a key, [`tf`] fills `{name}` placeholders,
//!   [`tn`] picks the plural form (`key.one` / `key.few` / `key.other`).
//! - The language is global ([`set_lang`]); English is the default and the
//!   fallback for any key missing in another language.
//!
//! Adding a language: copy `locales/en.toml`, translate the values, add a
//! [`Lang`] variant with its file and plural rule.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// Supported UI languages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    En,
    Sr,
}

impl Lang {
    pub const ALL: &'static [Lang] = &[Lang::En, Lang::Sr];

    /// Short code used in config files (`en`, `sr`).
    pub const fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Sr => "sr",
        }
    }

    /// Language name in that language (for the picker).
    pub const fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Sr => "Srpski",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.iter().copied().find(|l| l.code() == code)
    }

    fn source(self) -> &'static str {
        match self {
            Lang::En => include_str!("../locales/en.toml"),
            Lang::Sr => include_str!("../locales/sr.toml"),
        }
    }

    /// Plural category for `n`.
    fn plural(self, n: u64) -> &'static str {
        match self {
            Lang::En => {
                if n == 1 {
                    "one"
                } else {
                    "other"
                }
            }
            // Serbian: 1, 21, 31… → one; 2–4, 22–24… → few; the rest → other.
            Lang::Sr => match (n % 10, n % 100) {
                (1, r) if r != 11 => "one",
                (2..=4, r) if !(12..=14).contains(&r) => "few",
                _ => "other",
            },
        }
    }

    fn index(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Sr => 1,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Sets the UI language for the whole app.
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang.index(), Ordering::Relaxed);
}

/// Current UI language.
pub fn lang() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::Sr,
        _ => Lang::En,
    }
}

type Table = HashMap<String, String>;

fn parse(src: &str) -> Table {
    let value: toml::Table = src.parse().expect("locale file is valid TOML");
    let mut out = Table::new();
    flatten("", &toml::Value::Table(value), &mut out);
    out
}

/// `[a] b = "x"` → `a.b = "x"`.
fn flatten(prefix: &str, v: &toml::Value, out: &mut Table) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out);
            }
        }
        toml::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        other => {
            out.insert(prefix.to_string(), other.to_string());
        }
    }
}

fn table(lang: Lang) -> &'static Table {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| Lang::ALL.iter().map(|l| parse(l.source())).collect());
    &tables[lang.index() as usize]
}

fn lookup(lang: Lang, key: &str) -> String {
    table(lang)
        .get(key)
        .or_else(|| table(Lang::En).get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Text for `key` in the current language.
pub fn t(key: &str) -> String {
    lookup(lang(), key)
}

/// Text with `{name}` placeholders filled in.
pub fn tf(key: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut s = t(key);
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), &value.to_string());
    }
    s
}

/// Plural text: `key.one` / `key.few` / `key.other`, with `{n}` filled in.
pub fn tn(key: &str, n: u64) -> String {
    let l = lang();
    let form = format!("{key}.{}", l.plural(n));
    let text = table(l)
        .get(&form)
        .or_else(|| table(l).get(&format!("{key}.other")))
        .cloned()
        .unwrap_or_else(|| lookup(Lang::En, &format!("{key}.{}", Lang::En.plural(n))));
    text.replace("{n}", &n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(s: &str) -> BTreeSet<String> {
        s.split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|(n, _)| n.to_string()))
            .collect()
    }

    /// Every language has the same keys (plural forms aside) and the same placeholders.
    #[test]
    fn languages_have_same_keys_and_placeholders() {
        let base = |k: &str| {
            k.trim_end_matches(".one")
                .trim_end_matches(".few")
                .trim_end_matches(".other")
                .to_string()
        };
        let en = table(Lang::En);
        for &l in Lang::ALL {
            let other = table(l);
            let a: BTreeSet<_> = en.keys().map(|k| base(k)).collect();
            let b: BTreeSet<_> = other.keys().map(|k| base(k)).collect();
            assert_eq!(a, b, "keys differ for {l:?}");
            for (k, v) in other {
                if let Some(e) = en.get(k) {
                    assert_eq!(placeholders(e), placeholders(v), "{l:?} {k}");
                }
            }
        }
    }

    #[test]
    fn plural_forms_and_fallback() {
        set_lang(Lang::Sr);
        assert_eq!(tn("list.tracks", 1), "1 pesma");
        assert_eq!(tn("list.tracks", 3), "3 pesme");
        assert_eq!(tn("list.tracks", 11), "11 pesama");
        assert_eq!(tn("list.tracks", 21), "21 pesma");
        set_lang(Lang::En);
        assert_eq!(tn("list.tracks", 1), "1 song");
        assert_eq!(tn("list.tracks", 3), "3 songs");
        assert_eq!(t("no.such.key"), "no.such.key");
        assert_eq!(tf("home.greeting", &[("name", &"Ana")]), "Hi, Ana");
    }
}
