use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

pub(crate) fn timestamp(text: &str) -> Option<NaiveDateTime> {
    if !text.is_ascii() || !matches!(text.len(), 17 | 21) || text.as_bytes()[8] != b'-' {
        return None;
    }
    Some(date(&text[..8])?.and_time(time(&text[9..])?))
}
fn time(text: &str) -> Option<NaiveTime> {
    let format = match text.len() {
        8 => "%H:%M:%S",
        12 => "%H:%M:%S%.3f",
        _ => return None,
    };
    let time = NaiveTime::parse_from_str(text, format).ok()?;
    (time.format(format).to_string() == text).then_some(time)
}
fn date(text: &str) -> Option<NaiveDate> {
    if text.len() != 8 || !digits(text) {
        return None;
    }
    NaiveDate::parse_from_str(text, "%Y%m%d").ok()
}
fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn month_year(text: &str) -> bool {
    if !text.is_ascii() || text.len() < 6 || date(&format!("{}01", &text[..6])).is_none() {
        return false;
    }
    matches!(&text[6..], "" | "w1" | "w2" | "w3" | "w4" | "w5") || date(text).is_some()
}

fn decimal(text: &str) -> bool {
    let number = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    (digits(whole) || digits(fraction))
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
}

pub(crate) fn valid(kind: &str, text: &str) -> bool {
    check_type(kind, text).unwrap_or(false)
}
pub(crate) fn known_type(kind: &str) -> bool {
    check_type(kind, "").is_some()
}
fn check_type(kind: &str, text: &str) -> Option<bool> {
    Some(match kind {
        "INT" => digits(text.strip_prefix('-').unwrap_or(text)),
        "NUMINGROUP" | "LENGTH" => digits(text) && text.parse::<u32>().is_ok(),
        "SEQNUM" | "TAGNUM" => digits(text) && text.parse::<u32>().is_ok_and(|n| n > 0),
        "DAYOFMONTH" => digits(text) && text.parse::<u8>().is_ok_and(|n| (1..=31).contains(&n)),
        "FLOAT" | "QTY" | "PRICE" | "PRICEOFFSET" | "AMT" | "PERCENTAGE" => decimal(text),
        "BOOLEAN" => matches!(text, "Y" | "N"),
        "CHAR" => text.len() == 1,
        "COUNTRY" | "CURRENCY" | "EXCHANGE" => {
            let size = match kind {
                "COUNTRY" => 2,
                "CURRENCY" => 3,
                _ => 4,
            };
            text.len() == size
                && text
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || (kind == "EXCHANGE" && b.is_ascii_digit()))
        }
        "UTCTIMESTAMP" | "TIME" => timestamp(text).is_some(),
        "UTCTIMEONLY" => time(text).is_some(),
        "UTCDATE" | "UTCDATEONLY" | "LOCALMKTDATE" | "DATE" => date(text).is_some(),
        "MONTHYEAR" => month_year(text),
        "MULTIPLECHARVALUE" => text.split(' ').all(|s| s.len() == 1),
        "MULTIPLEVALUESTRING" | "MULTIPLESTRINGVALUE" => text.split(' ').all(|s| !s.is_empty()),
        "STRING" | "DATA" | "XMLDATA" => true,
        _ => return None,
    })
}
