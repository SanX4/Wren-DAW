//! The date and time on the wall, for naming files.

/// A moment as a person reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl Stamp {
    /// The name an idea is given: `Idea 2026-12-12 14-30`. There are no colons,
    /// which a file name cannot have.
    pub fn idea_name(self) -> String {
        format!("Idea {:04}-{:02}-{:02} {:02}-{:02}", self.year, self.month, self.day, self.hour, self.minute)
    }
}

#[cfg(windows)]
#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
}

/// The local date and time now.
#[cfg(windows)]
pub fn now() -> Stamp {
    let mut time = SystemTime { year: 0, month: 0, day_of_week: 0, day: 0, hour: 0, minute: 0, second: 0, milliseconds: 0 };
    // SAFETY: `GetLocalTime` only fills in the structure it is given, which has
    // the layout of Windows' SYSTEMTIME.
    unsafe { GetLocalTime(&mut time) };
    Stamp { year: time.year, month: time.month as u8, day: time.day as u8, hour: time.hour as u8, minute: time.minute as u8 }
}

/// The date and time in UTC, where there is no way to ask for the local one.
#[cfg(not(windows))]
pub fn now() -> Stamp {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    from_unix(seconds)
}

/// The day a file was last changed, as `2026-12-01` (in UTC).
pub fn date_of(time: std::time::SystemTime) -> String {
    let seconds = time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let day = from_unix(seconds);
    format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

/// When a file was last changed, as `2026-12-01 14:05` (in UTC).
pub fn date_and_time(time: std::time::SystemTime) -> String {
    let seconds = time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let s = from_unix(seconds);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", s.year, s.month, s.day, s.hour, s.minute)
}

/// UTC from seconds since 1970 (Howard Hinnant's civil-from-days).
fn from_unix(seconds: u64) -> Stamp {
    let days = (seconds / 86_400) as i64;
    let of_day = seconds % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * shifted_month + 2) / 5 + 1) as u8;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 } as u8;
    let year = (year_of_era + era * 400 + i64::from(month <= 2)) as u16;
    Stamp { year, month, day, hour: (of_day / 3_600) as u8, minute: (of_day % 3_600 / 60) as u8 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idea_is_named_by_date_and_time() {
        let stamp = Stamp { year: 2026, month: 12, day: 2, hour: 9, minute: 5 };
        assert_eq!(stamp.idea_name(), "Idea 2026-12-02 09-05");
    }

    #[test]
    fn unix_time_becomes_a_date() {
        assert_eq!(from_unix(0), Stamp { year: 1970, month: 1, day: 1, hour: 0, minute: 0 });
        // 2026-12-12 14:30:59 UTC.
        assert_eq!(from_unix(1_797_085_859), Stamp { year: 2026, month: 12, day: 12, hour: 14, minute: 30 });
        // A leap day.
        assert_eq!(from_unix(1_709_210_096), Stamp { year: 2024, month: 2, day: 29, hour: 12, minute: 34 });
    }

    #[test]
    fn the_clock_gives_a_plausible_date() {
        let now = now();
        assert!((2024..2200).contains(&now.year) && (1..=12).contains(&now.month) && (1..=31).contains(&now.day));
        assert!(now.hour < 24 && now.minute < 60);
    }
}
