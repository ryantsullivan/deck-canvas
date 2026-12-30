//! How a number is written on a slide: thousands set apart, one count of decimals for a whole
//! chart, and short units on the number itself (`$1,900m`, `45%`). The same rule as text for the
//! renderers and as a format code for PowerPoint.

/// How the numbers of one chart are written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NumberFormat {
    pub prefix: String,
    pub suffix: String,
    pub decimals: usize,
    /// Thousands are not set apart, as in years.
    pub plain: bool,
}

const CURRENCIES: &str = "$€£¥₹";

/// The most decimals a chart's labels carry: two, or enough for two figures of its largest value
/// when that is smaller than a tenth.
fn most_decimals(largest: f64) -> usize {
    if largest >= 0.1 || largest <= 0.0 {
        return 2;
    }
    (1.0 - largest.log10().floor()).min(12.0) as usize
}

/// The decimals `v` needs, to `most`: 2 for 0.67, 0 for 1900.
fn decimals(v: f64, most: usize) -> usize {
    // What the label would round away anyway does not count.
    let slack = 0.5 * 10f64.powi(-(most as i32));
    (0..most)
        .find(|d| {
            let place = 10f64.powi(*d as i32);
            (v - (v * place).round() / place).abs() < slack
        })
        .unwrap_or(most)
}

/// The digits of `v`, which is not below zero, with halves rounded up from the number as people write
/// it: 0.63 for 0.625 and 1.01 for 1.005, as spreadsheets do.
fn rounded(v: f64, places: usize) -> String {
    // Fifteen figures, as a spreadsheet keeps, leave out what the binary number adds.
    let v: f64 = format!("{v:.14e}").parse().unwrap_or(v);
    let plain = format!("{v}");
    let (whole, part) = plain.split_once('.').unwrap_or((&plain, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(part.bytes().take(places)).collect();
    if part.as_bytes().get(places).is_some_and(|d| *d >= b'5') {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                break;
            }
            at -= 1;
            if digits[at] < b'9' {
                digits[at] += 1;
                break;
            }
            digits[at] = b'0';
        }
    }
    let kept = part.len().min(places);
    digits.extend(std::iter::repeat_n(b'0', places - kept));
    let mut text = String::from_utf8(digits).unwrap_or_default();
    if places > 0 {
        text.insert(text.len() - places, '.');
    }
    text
}

/// Whether two different numbers look the same with `places` decimals. A difference nobody would see
/// in the bars does not count, nor do numbers that get decimals of their own.
fn alike(sorted: &[f64], places: usize) -> bool {
    let digits = |v: f64| (v < 0.0, rounded(v.abs(), places));
    sorted.windows(2).any(|w| {
        let apart = (w[1] - w[0]).abs() > w[0].abs().max(w[1].abs()) * 0.005;
        apart && w.iter().all(|v| !lost(*v, places)) && digits(w[0]) == digits(w[1])
    })
}

/// Whether rounding to `places` changes a small number so much that it says something else.
fn lost(v: f64, places: usize) -> bool {
    let v = v.abs();
    let shown: f64 = rounded(v, places).parse().unwrap_or(v);
    v > 1e-12 && (shown - v).abs() > v * 0.2
}

/// Units short enough to sit on each number, as what goes before and after it: `$m` is `$` and
/// `m`. `None` for words such as `hours`, which are said once instead.
fn on_the_number(units: &str) -> Option<(&str, &str)> {
    let units = units.trim();
    let split = units.char_indices().find(|(_, c)| !CURRENCIES.contains(*c)).map(|(i, _)| i);
    let (before, after) = units.split_at(split.unwrap_or(units.len()));
    let after = after.trim();
    let short = ["", "%", "x", "k", "K", "m", "M", "bn", "B", "tn", "pp", "°C", "°F"];
    short.contains(&after).then_some((before, after))
}

/// Units said once, beside the chart's title, because they are too long for each number.
pub fn spoken_units(units: Option<&str>) -> Option<&str> {
    units.map(str::trim).filter(|u| !u.is_empty() && on_the_number(u).is_none())
}

impl NumberFormat {
    /// The format for `values`: as many decimals as any of them needs, to two at most
    /// unless they are all very small or two of them would look the same.
    pub fn of(values: impl IntoIterator<Item = f64>, units: Option<&str>) -> Self {
        let values: Vec<f64> = values.into_iter().filter(|v| v.is_finite()).collect();
        let most = most_decimals(values.iter().map(|v| v.abs()).fold(0.0, f64::max));
        let mut decimals = values.iter().map(|v| decimals(*v, most)).max().unwrap_or(0);
        let mut sorted = values;
        sorted.sort_by(f64::total_cmp);
        while decimals >= most && decimals < most + 2 && alike(&sorted, decimals) {
            decimals += 1;
        }
        let (prefix, suffix) = units.and_then(on_the_number).unwrap_or_default();
        NumberFormat { prefix: prefix.into(), suffix: suffix.into(), decimals, plain: false }
    }

    /// The format for an axis of steps of `step`, which shows each step apart from the next.
    pub fn of_steps(step: f64, units: Option<&str>) -> Self {
        let decimals = decimals(step, most_decimals(step).max(2));
        NumberFormat { decimals, ..Self::of([], units) }
    }

    /// Whether `values` read as years, which are written without a comma.
    pub fn years(mut values: impl Iterator<Item = f64>) -> bool {
        values.all(|v| v.fract() == 0.0 && (1900.0..=2100.0).contains(&v))
    }

    /// The format for one value: this one, or one with more decimals where this would round the value
    /// to nothing or close to it.
    pub fn of_one(&self, v: f64) -> NumberFormat {
        if !v.is_finite() || self.decimals == 0 && v.abs() >= 1.0 || !lost(v, self.decimals) {
            return self.clone();
        }
        // Two figures of it.
        let most = (1.0 - v.abs().log10().floor()).clamp(0.0, 14.0) as usize;
        NumberFormat { decimals: decimals(v, most).max(self.decimals), ..self.clone() }
    }

    /// The number of one bar or point as text.
    pub fn label(&self, v: f64) -> String {
        self.of_one(v).text(v)
    }

    /// The number as text, such as `-$1,900.5m`.
    pub fn text(&self, v: f64) -> String {
        let digits = rounded(v.abs(), self.decimals);
        let (whole, rest) = digits.split_at(digits.find('.').unwrap_or(digits.len()));
        let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
        for (i, c) in whole.chars().enumerate() {
            if !self.plain && i > 0 && (whole.len() - i).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(c);
        }
        // Nothing left after rounding is plain zero, not minus zero.
        let minus =
            if v < 0.0 && digits.bytes().any(|b| (b'1'..=b'9').contains(&b)) { "-" } else { "" };
        format!("{minus}{}{grouped}{rest}{}", self.prefix, self.suffix)
    }

    fn quoted(text: &str) -> String {
        if text.is_empty() { String::new() } else { format!("\"{text}\"") }
    }

    /// The same format as a spreadsheet format code, such as `"$"#,##0.0"m"`.
    pub fn code(&self) -> String {
        let decimals = match self.decimals {
            0 => String::new(),
            n => format!(".{}", "0".repeat(n)),
        };
        let whole = if self.plain { "0" } else { "#,##0" };
        format!("{}{whole}{decimals}{}", Self::quoted(&self.prefix), Self::quoted(&self.suffix))
    }

    /// The format code for an axis from zero whose steps PowerPoint picks, on a chart whose
    /// largest value is `largest`. A short axis may step by fractions, so it shows each step as it is.
    pub fn axis_code(&self, largest: f64) -> String {
        let number = if self.plain {
            "0"
        } else if largest >= 10.0 {
            "#,##0"
        } else {
            "General"
        };
        format!("{}{number}{}", Self::quoted(&self.prefix), Self::quoted(&self.suffix))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_set_thousands_apart_and_share_their_decimals() {
        let plain = NumberFormat::of([300.0, 1900.0, 1_234_567.0], None);
        assert_eq!(plain.text(300.0), "300");
        assert_eq!(plain.text(1900.0), "1,900");
        assert_eq!(plain.text(-1_234_567.0), "-1,234,567");
        assert_eq!(plain.code(), "#,##0");
        let tenths = NumberFormat::of([0.5, 2.0, f64::NAN], None);
        assert_eq!((tenths.text(2.0), tenths.text(0.5)), ("2.0".into(), "0.5".into()));
        assert_eq!(NumberFormat::of([2.0 / 3.0], None).text(2.0 / 3.0), "0.67");
        assert_eq!(NumberFormat::of([0.1 + 0.2], None).text(0.1 + 0.2), "0.3");
        assert_eq!(NumberFormat::of([0.001, 0.002, 0.004], None).text(0.002), "0.002");
        assert_eq!(NumberFormat::of([0.001, 45.0], None).text(45.0), "45");
        assert_eq!(NumberFormat::default().text(-0.001), "0");
        assert_eq!(NumberFormat::default().text(999.6), "1,000");
    }

    #[test]
    fn halves_round_up_as_spreadsheets_have_them() {
        let two = NumberFormat { decimals: 2, ..Default::default() };
        let said = [0.625, 1.005, 0.994, 0.995, 9.999, 1e15, 0.1 + 0.2].map(|v| two.text(v));
        assert_eq!(
            said,
            ["0.63", "1.01", "0.99", "1.00", "10.00", "1,000,000,000,000,000.00", "0.30"]
        );
        assert_eq!(NumberFormat::default().text(-2.5), "-3");
    }

    #[test]
    fn small_numbers_are_not_rounded_away() {
        let f = NumberFormat::of([0.0021, 0.0000034, 0.0], None);
        assert_eq!([0.0021, 0.0000034, 0.0].map(|v| f.label(v)), ["0.0021", "0.0000034", "0.0000"]);
        let f = NumberFormat::of([0.025, 0.0345, 1.005], None);
        assert_eq!([0.025, 0.0345, 1.005].map(|v| f.label(v)), ["0.025", "0.035", "1.005"]);
        // Two that nobody can tell apart stay short.
        let f = NumberFormat::of([33.3333, 33.3341, 12.0], None);
        assert_eq!(f.label(12.0), "12.00");
        assert_eq!(NumberFormat::of([45.0, 0.001], None).label(0.001), "0.001");
    }

    #[test]
    fn short_units_sit_on_the_number_and_words_are_said_once() {
        let money = NumberFormat::of([1900.0, 2.5], Some("$m"));
        assert_eq!(money.text(-1900.0), "-$1,900.0m");
        assert_eq!(money.code(), "\"$\"#,##0.0\"m\"");
        assert_eq!(NumberFormat::of([45.0], Some("%")).text(45.0), "45%");
        assert_eq!(NumberFormat::of([45.0], Some(" € ")).text(45.0), "€45");
        assert_eq!(NumberFormat::of([45.0], Some("hours")).text(45.0), "45");
        assert_eq!(spoken_units(Some("hours")), Some("hours"));
        assert_eq!(spoken_units(Some("$ per claim")), Some("$ per claim"));
        assert_eq!(spoken_units(Some("$m")), None);
        assert_eq!(spoken_units(Some(" ")), None);
    }

    #[test]
    fn steps_stay_apart_and_years_have_no_comma() {
        assert_eq!(NumberFormat::of_steps(0.002, None).text(0.912), "0.912");
        assert_eq!(NumberFormat::of_steps(2.5, None).text(5.0), "5.0");
        assert_eq!(NumberFormat::of_steps(500.0, Some("$m")).text(1500.0), "$1,500m");
        assert!(NumberFormat::years([2019.0, 2027.0].into_iter()));
        assert!(!NumberFormat::years([2019.0, 2500.0].into_iter()));
        let year = NumberFormat { plain: true, ..Default::default() };
        assert_eq!((year.text(2027.0), year.axis_code(8.0)), ("2027".into(), "0".into()));
    }

    #[test]
    fn a_short_axis_keeps_its_fractions() {
        let format = NumberFormat::of([1.0], Some("%"));
        assert_eq!(format.axis_code(4.0), "General\"%\"");
        assert_eq!(format.axis_code(40.0), "#,##0\"%\"");
    }
}
