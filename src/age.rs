//! Session age as `zellij list-sessions` prints it.

/// Seconds in the year that Zellij's duration format uses (365.25 days).
const YEAR: u64 = 31_557_600;
/// Seconds in the month that Zellij's duration format uses (30.44 days).
const MONTH: u64 = 2_630_016;
const DAY: u64 = 86_400;
const HOUR: u64 = 3600;
const MINUTE: u64 = 60;

/// Time since Zellij created a session or, for an exited one, last saved it.
///
/// A smaller age is a newer session, so ages sort newest first.
///
/// # Examples
///
/// ```
/// use ouro_terminal_picker::Age;
///
/// let age = Age::parse_zellij("10days 7h 11m 4s").unwrap();
/// assert_eq!(age.as_secs(), 10 * 86_400 + 7 * 3600 + 11 * 60 + 4);
/// assert_eq!(age.compact(), "10d");
/// assert!(Age::from_secs(8) < age);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Age(u64);

impl Age {
    /// An age of `secs` seconds.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Age;
    ///
    /// assert_eq!(Age::from_secs(90).as_secs(), 90);
    /// ```
    pub const fn from_secs(secs: u64) -> Self {
        Self(secs)
    }

    /// The age in seconds.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Age;
    ///
    /// assert_eq!(Age::from_secs(0).as_secs(), 0);
    /// ```
    pub const fn as_secs(self) -> u64 {
        self.0
    }

    /// Parse the duration between `[Created ` and ` ago]` of a session line.
    ///
    /// The format is a list of numbers with a unit each, largest first, separated by spaces:
    /// `years`/`year`, `months`/`month`, `days`/`day`, `h`, `m`, `s` (and `ms`, `us`, `ns`, which
    /// count as nothing). Anything else gives `None`, and the caller keeps the text instead.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Age;
    ///
    /// assert_eq!(Age::parse_zellij("1m 34s"), Some(Age::from_secs(94)));
    /// assert_eq!(Age::parse_zellij("a while"), None);
    /// ```
    pub fn parse_zellij(text: &str) -> Option<Self> {
        let mut total: u64 = 0;
        let mut parts = 0_usize;
        for part in text.split_whitespace() {
            let digits = part.chars().take_while(char::is_ascii_digit).count();
            let (number, unit) = part.split_at_checked(digits)?;
            let number: u64 = number.parse().ok()?;
            let unit_secs = match unit {
                "years" | "year" => YEAR,
                "months" | "month" => MONTH,
                "days" | "day" => DAY,
                "h" => HOUR,
                "m" => MINUTE,
                "s" => 1,
                "ms" | "us" | "ns" => 0,
                _ => return None,
            };
            total = total.checked_add(number.checked_mul(unit_secs)?)?;
            parts += 1;
        }
        (parts > 0).then_some(Self(total))
    }

    /// The age with its largest unit only: `42s`, `11m`, `7h`, `10d`, `3mo`, `2y`.
    ///
    /// Days are used below 60 days and months below 24 months.
    ///
    /// # Examples
    ///
    /// ```
    /// use ouro_terminal_picker::Age;
    ///
    /// assert_eq!(Age::from_secs(59).compact(), "59s");
    /// assert_eq!(Age::from_secs(3 * 3600 + 5).compact(), "3h");
    /// assert_eq!(Age::from_secs(90 * 86_400).compact(), "2mo");
    /// ```
    pub fn compact(self) -> String {
        let secs = self.0;
        if secs < MINUTE {
            format!("{secs}s")
        } else if secs < HOUR {
            format!("{}m", secs / MINUTE)
        } else if secs < DAY {
            format!("{}h", secs / HOUR)
        } else if secs < 60 * DAY {
            format!("{}d", secs / DAY)
        } else if secs < 24 * MONTH {
            format!("{}mo", secs / MONTH)
        } else {
            format!("{}y", secs / YEAR)
        }
    }
}
