use super::{Document, Kind, Output, Table};
use chrono::{DateTime, Datelike, SecondsFormat, Utc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Auto,
    Seconds,
    Milliseconds,
    Rfc3339,
}

impl Unit {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Seconds, Self::Milliseconds, Self::Rfc3339];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Guess units",
            Self::Seconds => "Unix seconds",
            Self::Milliseconds => "Unix milliseconds",
            Self::Rfc3339 => "RFC 3339",
        }
    }
}

fn looks_like_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
}

fn decimal_parts(s: &str) -> (&str, Option<&str>) {
    let absolute = s.strip_prefix(['-', '+']).unwrap_or(s);
    match absolute.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (absolute, None),
    }
}

pub fn looks_like_time(input: &str) -> bool {
    if looks_like_date(input) {
        return true;
    }
    let (whole, fraction) = decimal_parts(input);
    ((whole == "0" && fraction.is_none()) || matches!(whole.len(), 9 | 10 | 12 | 13))
        && whole.bytes().all(|b| b.is_ascii_digit())
        && fraction.is_none_or(|s| s.bytes().all(|b| b.is_ascii_digit()))
}

const RANGE: &str = "Timestamp is outside years 0000–9999. Check the seconds/milliseconds setting.";

fn from_unix(input: &str, decimals: u32) -> Result<DateTime<Utc>, String> {
    let (whole, fraction) = decimal_parts(input);
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return Err(
            "Expected a signed or unsigned decimal timestamp, without a unit suffix.".into(),
        );
    }
    let whole = whole.parse::<u64>().map_err(|_| RANGE)?;
    let fraction = match fraction {
        None => 0,
        Some(s)
            if !s.is_empty()
                && s.len() <= decimals as usize
                && s.bytes().all(|b| b.is_ascii_digit()) =>
        {
            i128::from(s.parse::<u32>().map_err(|_| RANGE)?)
                * 10_i128.pow(decimals - s.len() as u32)
        }
        _ => {
            return Err(format!(
                "Use 1 to {decimals} fractional digits after the decimal point."
            ));
        }
    };
    let nanos = i128::from(whole) * 10_i128.pow(decimals) + fraction;
    let nanos = if input.starts_with('-') {
        -nanos
    } else {
        nanos
    };
    // chrono stores a floor second plus a positive remainder, including before 1970.
    let secs = i64::try_from(nanos.div_euclid(1_000_000_000)).map_err(|_| RANGE)?;
    DateTime::from_timestamp(secs, nanos.rem_euclid(1_000_000_000) as u32).ok_or(RANGE.into())
}

fn decimal(nanos: i128, digits: u32) -> String {
    let scale = 10_i128.pow(digits);
    let sign = if nanos < 0 { "-" } else { "" };
    let n = nanos.abs();
    let tail = format!("{:0width$}", n % scale, width = digits as usize);
    let fraction = tail.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{sign}{}{point}{fraction}", n / scale)
}

pub fn parse(input: &str, unit: Unit) -> Result<Document, String> {
    let unit = match unit {
        Unit::Auto if looks_like_date(input) => Unit::Rfc3339,
        Unit::Auto if decimal_parts(input).0.len() >= 12 => Unit::Milliseconds,
        Unit::Auto => Unit::Seconds,
        other => other,
    };
    let time = match unit {
        Unit::Seconds => from_unix(input, 9)?,
        Unit::Milliseconds => from_unix(input, 6)?,
        Unit::Rfc3339 => {
            if input
                .split_once('.')
                .is_some_and(|(_, rest)| rest.bytes().take_while(u8::is_ascii_digit).count() > 9)
            {
                return Err("RFC 3339 fractions are limited to nine digits.".into());
            }
            DateTime::parse_from_rfc3339(input)
                .map_err(|_| "Use RFC 3339 with a date, time and Z or a numeric UTC offset.")?
                .to_utc()
        }
        Unit::Auto => unreachable!(),
    };
    if !(0..=9999).contains(&time.year()) {
        return Err(RANGE.into());
    }
    if time.timestamp_subsec_nanos() >= 1_000_000_000 {
        return Err("Leap seconds are ambiguous in Unix time and are not supported.".into());
    }
    let nanos =
        i128::from(time.timestamp()) * 1_000_000_000 + i128::from(time.timestamp_subsec_nanos());
    let seconds = decimal(nanos, 9);
    let millis = decimal(nanos, 6);
    let utc = time.to_rfc3339_opts(SecondsFormat::AutoSi, true);
    let mut table = Table::new(&["Representation", "Value"]);
    table.pair("UTC", &utc);
    table.pair("Unix seconds", &seconds);
    table.pair("Unix milliseconds", &millis);
    table.pair("Weekday (UTC)", time.format("%A").to_string());
    table.pair("Date (UTC)", time.format("%Y-%m-%d").to_string());
    table.pair("Time (UTC)", time.format("%H:%M:%S%.f").to_string());
    Ok(Document {
        kind: Kind::Timestamp,
        summary: format!("{} → UTC", unit.label()),
        table,
        outputs: vec![
            Output::new("Format", utc, "txt"),
            Output::new(
                "Compact",
                time.format("%Y%m%dT%H%M%S%.fZ").to_string(),
                "txt",
            ),
            Output::new("Seconds", seconds, "txt"),
            Output::new("Milliseconds", millis, "txt"),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_milliseconds_and_offsets_share_an_instant_without_floating_point() {
        for input in [
            "1704067200.123456789",
            "1704067200123.456789",
            "2023-12-31T19:00:00.123456789-05:00",
        ] {
            let doc = parse(input, Unit::Auto).unwrap();
            assert_eq!(doc.outputs[0].text, "2024-01-01T00:00:00.123456789Z");
            assert_eq!(doc.outputs[2].text, "1704067200.123456789");
            assert_eq!(doc.outputs[3].text, "1704067200123.456789");
        }
    }

    #[test]
    fn negative_epoch_and_ambiguous_units_are_explicit() {
        let millis = parse("-1", Unit::Milliseconds).unwrap();
        assert_eq!(millis.outputs[0].text, "1969-12-31T23:59:59.999Z");
        assert_eq!(millis.outputs[2].text, "-0.001");
        assert_eq!(
            parse("-1", Unit::Seconds).unwrap().outputs[0].text,
            "1969-12-31T23:59:59Z"
        );
        assert_eq!(
            parse("0", Unit::Auto).unwrap().outputs[0].text,
            "1970-01-01T00:00:00Z"
        );
    }

    #[test]
    fn impossible_dates_missing_offsets_overflow_and_excess_precision_are_errors() {
        for (s, unit) in [
            ("2024-02-30T12:00:00Z", Unit::Rfc3339),
            ("2024-02-01T12:00:00", Unit::Rfc3339),
            ("9999999999999999999999999999", Unit::Milliseconds),
            ("2024-01-01T00:00:00.1234567890Z", Unit::Rfc3339),
            ("0.0000001", Unit::Milliseconds),
            ("1e5", Unit::Seconds),
        ] {
            assert!(parse(s, unit).is_err(), "{s}");
        }
    }
}
