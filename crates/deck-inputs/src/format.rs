//! What a spreadsheet's number format says a number is: a date, a time, a percentage, or a plain
//! number. The same stored value, 46112, is a count under one format and 31 March 2026 under
//! another.

/// How a cell's number is meant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Plain,
    Percent,
    /// Shown in thousands, millions and so on: how many times it is divided by a thousand.
    Scaled(u8),
    /// Time that runs past a day, as `[h]:mm` shows it.
    Elapsed {
        unit: Unit,
        seconds: bool,
    },
    Date {
        year: bool,
        month: bool,
        day: bool,
        time: bool,
        seconds: bool,
    },
}

/// What a length of time is counted in: the first part of how it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Hours,
    Minutes,
    Seconds,
}

impl Unit {
    pub fn name(self) -> &'static str {
        match self {
            Unit::Hours => "hours",
            Unit::Minutes => "minutes",
            Unit::Seconds => "seconds",
        }
    }

    fn in_a_day(self) -> f64 {
        match self {
            Unit::Hours => 24.0,
            Unit::Minutes => 1440.0,
            Unit::Seconds => 86_400.0,
        }
    }
}

/// A length of time stored in days, as it is shown and as a count of its unit.
pub fn elapsed(days: f64, unit: Unit, seconds: bool) -> (String, f64) {
    let sign = if days < 0.0 { "-" } else { "" };
    let total = (days.abs() * 86_400.0).round() as i64;
    let (minutes, secs) = (total / 60 % 60, total % 60);
    let shown = match (unit, seconds) {
        (Unit::Hours, false) => format!("{sign}{}:{minutes:02}", total / 3600),
        (Unit::Hours, true) => format!("{sign}{}:{minutes:02}:{secs:02}", total / 3600),
        (Unit::Minutes, false) => format!("{sign}{}", total / 60),
        (Unit::Minutes, true) => format!("{sign}{}:{secs:02}", total / 60),
        (Unit::Seconds, _) => format!("{sign}{total}"),
    };
    (shown, days * unit.in_a_day())
}

const DAY: Look = Look::Date { year: true, month: true, day: true, time: false, seconds: false };
const TIME: Look = Look::Date { year: false, month: false, day: false, time: true, seconds: false };

/// The formats every workbook has without writing them down.
pub fn built_in(id: u32) -> Look {
    match id {
        9 | 10 => Look::Percent,
        14..=16 | 27..=31 | 36 | 50..=54 | 57 | 58 => DAY,
        17 => Look::Date { year: true, month: true, day: false, time: false, seconds: false },
        18 | 20 | 32 | 33 | 55 | 56 => TIME,
        19 | 21 | 34 | 35 | 45 | 47 => {
            Look::Date { year: false, month: false, day: false, time: true, seconds: true }
        }
        22 => Look::Date { year: true, month: true, day: true, time: true, seconds: false },
        46 => Look::Elapsed { unit: Unit::Hours, seconds: true },
        _ => Look::Plain,
    }
}

/// One section of a format code, with its words and gaps taken out.
#[derive(Default)]
struct Section {
    letters: String,
    elapsed: Option<Unit>,
    /// Whether it is only for numbers that meet a condition, such as `[=0]`.
    condition: bool,
}

fn sections(code: &str) -> Vec<Section> {
    let mut out = vec![Section::default()];
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        let section = out.last_mut().expect("one section at least");
        match c {
            // Words, single characters shown as they are, and gaps as wide as a character.
            '"' => drop(chars.by_ref().find(|c| *c == '"')),
            '\\' | '_' | '*' => drop(chars.next()),
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                let inside = inside.to_lowercase();
                let only = |unit: char| !inside.is_empty() && inside.chars().all(|c| c == unit);
                for (letter, unit) in
                    [('h', Unit::Hours), ('m', Unit::Minutes), ('s', Unit::Seconds)]
                {
                    if only(letter) {
                        section.elapsed = Some(unit);
                    }
                }
                section.condition |= inside.starts_with(['=', '<', '>']);
            }
            ';' => out.push(Section::default()),
            c => section.letters.extend(c.to_lowercase()),
        }
    }
    out
}

/// Read a format code, such as `d mmm yyyy` or `0.0%;[Red]-0.0%`. The first section is how numbers
/// above zero look, unless it is only for some of them.
pub fn read(code: &str) -> Look {
    let sections = sections(code);
    let section = sections.iter().find(|s| !s.condition).unwrap_or(&sections[0]);
    let letters = &section.letters;
    let has = |c: char| letters.contains(c);
    if let Some(unit) = section.elapsed {
        return Look::Elapsed { unit, seconds: has('s') };
    }
    if has('%') {
        return Look::Percent;
    }
    let (year, day, time, seconds) = (has('y'), has('d'), has('h') || has('s'), has('s'));
    // `m` is minutes in a time, and months anywhere else.
    let month = has('m') && (year || day || !time);
    if year || month || day || time {
        return Look::Date { year, month, day, time, seconds };
    }
    // Commas after the last digit each divide by a thousand; between digits they only set them apart.
    let after = letters.rfind(['0', '#', '?']).map_or("", |at| &letters[at + 1..]);
    match after.chars().take_while(|c| *c == ',').count() {
        0 => Look::Plain,
        n => Look::Scaled(n.min(4) as u8),
    }
}

/// The year, month and day of a count of days since 1 January 1970.
fn civil(days: i64) -> (i64, usize, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month as usize, doy - (153 * mp + 2) / 5 + 1)
}

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A stored number as the date or time it stands for, or `None` when it is outside the calendar.
/// Dates are written `2026-03-31`, months `Mar 2026`, times `14:30`.
pub fn date(serial: f64, look: Look, from_1904: bool) -> Option<String> {
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let total = (serial * 86_400.0).round() as i64;
    let (whole, clock) = (total / 86_400, total % 86_400);
    let (hours, minutes, secs) = (clock / 3600, clock / 60 % 60, clock % 60);
    let (year, month, day, time, seconds) = match look {
        Look::Date { year, month, day, time, seconds } => (year, month, day, time, seconds),
        _ => return None,
    };
    // The 1900 calendar counts a 29 February 1900 that never was.
    let epoch = match (from_1904, whole) {
        (true, _) => -24_107,
        (false, 0..60) => -25_568,
        (false, _) => -25_569,
    };
    let (y, m, d) = civil(whole + epoch);
    let name = MONTHS[m - 1];
    let date = match (year, month, day) {
        (false, false, false) => String::new(),
        (true, true, false) => format!("{name} {y}"),
        (true, false, false) => y.to_string(),
        (false, true, false) => name.to_string(),
        _ => format!("{y:04}-{m:02}-{d:02}"),
    };
    let time = match (time, seconds) {
        (false, _) => String::new(),
        (true, false) => format!("{hours:02}:{minutes:02}"),
        (true, true) => format!("{hours:02}:{minutes:02}:{secs:02}"),
    };
    Some(format!("{date} {time}").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_codes_say_what_a_number_is() {
        for plain in ["General", "#,##0.00", "0.00E+00", "\"days\" 0", "#,##0_d", "[Red]0", "0\\h"]
        {
            assert_eq!(read(plain), Look::Plain, "{plain}");
        }
        assert_eq!(read("0.0%;[Red]-0.0%"), Look::Percent);
        assert_eq!(read("[=0]\"-\";0.0%"), Look::Percent);
        assert_eq!(read("#,##0.0,,\"m\""), Look::Scaled(2));
        let long = |code: &str, v: f64| match read(code) {
            Look::Elapsed { unit, seconds } => elapsed(v, unit, seconds),
            look => panic!("{code} is {look:?}"),
        };
        assert_eq!(long("[h]:mm", 1.5), ("36:00".into(), 36.0));
        assert_eq!(long("[hh]:mm:ss", 1.5), ("36:00:00".into(), 36.0));
        assert_eq!(long("[m]:ss", 12.5 / 1440.0), ("12:30".into(), 12.5));
        assert_eq!(long("[ss]", -1.0 / 1440.0), ("-60".into(), -60.0));
        let shown = |code: &str, v: f64| date(v, read(code), false).unwrap();
        assert_eq!(shown("d mmm yyyy", 46_112.0), "2026-03-31");
        assert_eq!(shown("[$-409]mmm\\-yy;@", 46_112.0), "Mar 2026");
        assert_eq!(shown("yyyy", 46_112.0), "2026");
        assert_eq!(shown("mmm", 46_112.0), "Mar");
        assert_eq!(shown("dd/mm/yyyy hh:mm", 46_112.604_166_666_7), "2026-03-31 14:30");
        assert_eq!(shown("h:mm AM/PM", 0.75), "18:00");
        assert_eq!(shown("mm:ss", 0.000_706_018_5), "00:01:01");
    }

    #[test]
    fn both_calendars_count_from_their_own_first_day() {
        assert_eq!(date(1.0, DAY, false).unwrap(), "1900-01-01");
        assert_eq!(date(59.0, DAY, false).unwrap(), "1900-02-28");
        assert_eq!(date(61.0, DAY, false).unwrap(), "1900-03-01");
        assert_eq!(date(0.0, DAY, true).unwrap(), "1904-01-01");
        assert_eq!(date(44_650.0, DAY, true).unwrap(), "2026-03-31");
        assert_eq!(date(-1.0, DAY, false), None);
        assert_eq!(built_in(14), DAY);
    }
}
