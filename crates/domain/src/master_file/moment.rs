//! Dates and times as the dealer software writes them: "28 Dec 2026 10:48:06", "28DEC2026", "28/12/2026", "2026/12/28".

use jiff::civil::{Date, Time};

/// The month by its first three letters, large or small.
fn month(text: &str) -> Option<i8> {
    const NAMES: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let name = text.to_ascii_lowercase();
    NAMES.iter().position(|month| *month == name).and_then(|at| i8::try_from(at + 1).ok())
}

/// The pieces of digits and of letters in `text`, in order.
fn pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let kind = |c: char| {
        if c.is_ascii_digit() {
            1
        } else if c.is_ascii_alphabetic() {
            2
        } else {
            0
        }
    };
    let mut before = 0;
    for (at, c) in text.char_indices() {
        let now = kind(c);
        if now != before {
            if before != 0 {
                pieces.push(&text[start..at]);
            }
            start = at;
            before = now;
        }
    }
    if before != 0 {
        pieces.push(&text[start..]);
    }
    pieces
}

/// A date with a four-digit year: day first, or year first. Never month first, which could hide a wrong day.
pub(super) fn date(text: &str) -> Option<Date> {
    let pieces = pieces(text);
    let [first, second, third] = pieces[..] else { return None };
    let (day, middle, year) = if first.len() == 4 { (third, second, first) } else { (first, second, third) };
    if year.len() != 4 || day.len() > 2 {
        return None;
    }
    let month = month(middle).or_else(|| if middle.len() <= 2 { middle.parse().ok() } else { None })?;
    Date::new(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// The time of day in `text`, and what stands before and after it (the date, or nothing).
fn split_time(text: &str) -> Option<(Time, String)> {
    let word = text.split([' ', 'T']).find(|word| word.contains(':'))?;
    let mut parts = word.split(':');
    let (hour, minute) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let second = parts.next()?.split('.').next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((Time::new(hour, minute, second, 0).ok()?, text.replacen(word, " ", 1)))
}

/// The moment of a trade. `date_text` is given when the date stands in a column of its own. The date is None when the
/// line has only a time.
pub(super) fn date_and_time(date_text: Option<&str>, time_text: &str) -> Option<(Option<Date>, Time)> {
    let (time, rest) = split_time(time_text)?;
    if let Some(text) = date_text {
        return Some((Some(date(text)?), time));
    }
    let rest = rest.trim_end_matches(['T', ' ']);
    if rest.trim().is_empty() {
        return Some((None, time));
    }
    Some((Some(date(rest)?), time))
}

#[cfg(test)]
mod tests {
    use jiff::civil;

    use super::*;

    #[test]
    fn dates_are_read_in_the_ways_the_files_write_them() {
        let day = Some(civil::date(2026, 12, 8));
        for text in ["08DEC2026", "08Dec2026", "08 Dec 2026", "8-Dec-2026", "08/12/2026", "2026/12/08", "2026-12-08"] {
            assert_eq!(date(text), day, "{text}");
        }
        for text in ["", "08DEC", "08DEC26", "12/28/2026", "31 Nov 2026", "tomorrow", "08 Dezember 2026"] {
            assert_eq!(date(text), None, "{text}");
        }
    }

    #[test]
    fn times_are_read_with_the_date_beside_them_or_in_their_own_column() {
        let day = Some(civil::date(2026, 12, 28));
        let time = civil::time(10, 48, 6, 0);
        for text in ["28 Dec 2026 10:48:06", "28 DEC 2026 10:48:06", "2026-12-28T10:48:06", "28-12-2026 10:48:06.250"] {
            assert_eq!(date_and_time(None, text), Some((day, time)), "{text}");
        }
        assert_eq!(date_and_time(Some("2026/12/28"), "10:48:06"), Some((day, time)));
        assert_eq!(date_and_time(None, "10:48:06"), Some((None, time)));
        for text in ["28 Dec 2026", "10:48", "25:00:00", "10:48:06:07", ""] {
            assert_eq!(date_and_time(None, text), None, "{text}");
        }
        assert_eq!(date_and_time(Some("today"), "10:48:06"), None);
    }
}
