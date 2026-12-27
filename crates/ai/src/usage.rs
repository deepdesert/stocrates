//! How much of a plan is used, in a form that every program's answer is put
//! into.

use time::OffsetDateTime;

/// One limit of a plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    /// `Session`, `Weekly` or, for a limit on one model, that model's name.
    pub name: String,
    /// How much of it is used, in percent.
    pub used: f64,
    /// When it starts again, as the program says it.
    pub resets: Option<String>,
    pub resets_at: Option<OffsetDateTime>,
    /// Whether it holds for one model only.
    pub one_model: bool,
}

/// The limits of a plan, in the program's order. A login that pays by use has
/// none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Usage {
    pub limits: Vec<Limit>,
}

impl Usage {
    /// The limit that is nearest to its end, of those that hold for every
    /// model. One model's limit says nothing about the others.
    pub fn tightest(&self) -> Option<&Limit> {
        self.limits
            .iter()
            .filter(|l| !l.one_model)
            .max_by(|a, b| a.used.total_cmp(&b.used))
    }

    /// The limits for a place with room for a few words. Of those that hold for
    /// every model it has both or, when there are more than two, the tightest.
    /// A limit on one model comes in once it is nearly used up.
    pub fn in_brief(&self) -> Vec<&Limit> {
        let mut brief: Vec<&Limit> = self.limits.iter().filter(|l| !l.one_model).collect();
        if brief.len() > 2 {
            brief = self.tightest().into_iter().collect();
        }
        let nearly = |l: &&Limit| l.one_model && l.used >= NEARLY;
        brief.extend(self.limits.iter().filter(nearly));
        brief
    }
}

/// How much of a limit is used when it is nearly used up, in percent.
pub const NEARLY: f64 = 80.0;

/// The name of a limit that starts again after so many minutes.
pub(super) fn name_for(minutes: i64) -> String {
    match minutes {
        300 => "Session".to_string(),
        1_440 => "Daily".to_string(),
        10_080 => "Weekly".to_string(),
        40_000..=45_000 => "Monthly".to_string(),
        m if m >= 1_440 => format!("{} days", m / 1_440),
        m => format!("{} hours", (m + 59) / 60),
    }
}

/// How long it is until a moment, in the two largest units: `1d 19h`, `3h 5m`
/// or `12m`. A moment that has gone reads `now`.
pub fn until(moment: OffsetDateTime, now: OffsetDateTime) -> String {
    let minutes = ((moment - now).whole_seconds() + 59) / 60;
    match minutes {
        ..=0 => "now".to_string(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h {}m", minutes / 60, minutes % 60),
        _ => format!("{}d {}h", minutes / 1440, minutes % 1440 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a_limit_goes_by_the_time_it_takes() {
        for (minutes, name) in [
            (300, "Session"),
            (1_440, "Daily"),
            (10_080, "Weekly"),
            (43_200, "Monthly"),
            (4_320, "3 days"),
            (60, "1 hours"),
        ] {
            assert_eq!(name_for(minutes), name);
        }
    }

    #[test]
    fn a_few_words_name_what_matters_most() {
        let limit = |name: &str, used: f64, one_model: bool| Limit {
            name: name.to_string(),
            used,
            resets: None,
            resets_at: None,
            one_model,
        };
        let named = |limits: Vec<Limit>| -> Vec<String> {
            let usage = Usage { limits };
            usage.in_brief().iter().map(|l| l.name.clone()).collect()
        };
        let plan = || vec![limit("Session", 12.0, false), limit("Weekly", 52.0, false)];
        assert_eq!(named(plan()), ["Session", "Weekly"]);
        let mut with_model = plan();
        with_model.push(limit("Fable", 79.0, true));
        assert_eq!(named(with_model.clone()), ["Session", "Weekly"]);
        with_model[2].used = 100.0;
        assert_eq!(named(with_model), ["Session", "Weekly", "Fable"]);
        let mut many = plan();
        many.push(limit("Other models", 84.0, false));
        assert_eq!(named(many), ["Other models"]);
        assert!(named(Vec::new()).is_empty());
    }

    #[test]
    fn the_time_left_is_said_in_two_units() {
        let now = datetime!(2026-12-26 23:00 UTC);
        let left = |moment| until(moment, now);
        assert_eq!(left(datetime!(2026-12-28 18:00 UTC)), "1d 19h");
        assert_eq!(left(datetime!(2026-12-27 2:05 UTC)), "3h 5m");
        assert_eq!(left(datetime!(2026-12-26 23:11:30 UTC)), "12m");
        assert_eq!(left(datetime!(2026-12-26 22:59 UTC)), "now");
    }
}
