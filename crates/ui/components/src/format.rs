//! Formatiranje vremena za prikaz.

use std::time::Duration;

/// "3:07" ili "1:02:03" za duže od sat vremena.
pub fn format_duration(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Ukupno trajanje liste: "38 min" ili "2 h 5 min".
pub fn format_total(d: Duration) -> String {
    let mins = (d.as_secs() + 30) / 60;
    if mins >= 60 {
        format!("{} h {} min", mins / 60, mins % 60)
    } else {
        format!("{mins} min")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(format_duration(Duration::from_secs(0)), "0:00");
        assert_eq!(format_duration(Duration::from_secs(187)), "3:07");
        assert_eq!(format_duration(Duration::from_secs(3723)), "1:02:03");
    }

    #[test]
    fn totals() {
        assert_eq!(format_total(Duration::from_secs(38 * 60)), "38 min");
        assert_eq!(format_total(Duration::from_secs(125 * 60)), "2 h 5 min");
    }
}
