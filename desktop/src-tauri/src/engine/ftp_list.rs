//! FTP directory listings: MLSD lines (RFC 3659), Unix `ls -l` style LIST lines and DOS/IIS
//! LIST lines, plus the date formats they use. Pure functions, no I/O.

use crate::types::FileEntry;

use crate::util::permissions;
use chrono::{NaiveDate, NaiveDateTime, TimeZone, Utc};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// One MLSD line ("type=file;size=5;modify=20240105123000; name"). `None` for `.`/`..`
/// (`cdir`/`pdir`) and lines that are not MLSD facts.
pub fn parse_mlsd(line: &str) -> Option<FileEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (facts, name) = line.split_once(' ')?;
    if name.is_empty() || name == "." || name == ".." || !facts.contains('=') {
        return None;
    }
    let mut kind = String::new();
    let mut size = None;
    let mut modified = None;
    let mut mode = None;
    let (mut owner_name, mut owner_id, mut group_name, mut group_id) = (None, None, None, None);
    for fact in facts.split(';').filter(|f| !f.is_empty()) {
        let (key, value) = fact.split_once('=')?;
        match key.to_ascii_lowercase().as_str() {
            "type" => kind = value.to_ascii_lowercase(),
            "size" | "sizd" => size = value.parse::<u64>().ok(),
            "modify" => modified = parse_mlsd_time(value),
            "unix.mode" => mode = u32::from_str_radix(value, 8).ok(),
            "unix.ownername" => owner_name = Some(value.to_owned()),
            "unix.owner" | "unix.uid" => owner_id = Some(value.to_owned()),
            "unix.groupname" => group_name = Some(value.to_owned()),
            "unix.group" | "unix.gid" => group_id = Some(value.to_owned()),
            _ => {}
        }
    }
    if kind == "cdir" || kind == "pdir" {
        return None;
    }
    let is_directory = kind == "dir";
    let is_link = kind.starts_with("os.unix=symlink") || kind.starts_with("os.unix=slink");
    let type_char = if is_directory {
        'd'
    } else if is_link {
        'l'
    } else {
        '-'
    };
    Some(FileEntry {
        name: name.to_owned(),
        is_directory,
        is_link,
        size: if is_directory { None } else { size },
        modified,
        permissions: mode.map(|m| with_type(type_char, m)).unwrap_or_default(),
        owner: owner_name.or(owner_id).unwrap_or_default(),
        group: group_name.or(group_id).unwrap_or_default(),
    })
}

/// "rwx" bits with the given type character in front ("drwxr-xr-x").
fn with_type(type_char: char, mode: u32) -> String {
    let symbolic = permissions::symbolic(mode & 0o7777);
    format!("{type_char}{}", &symbolic[1..])
}

/// Splits off `n` whitespace-separated tokens; returns them and the rest of the line after the
/// whitespace that follows the last one (so names keep inner and trailing spaces).
fn tokens(line: &str, n: usize) -> Option<(Vec<&str>, &str)> {
    let mut out = Vec::with_capacity(n);
    let mut rest = line.trim_start();
    for _ in 0..n {
        let end = rest.find(char::is_whitespace)?;
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    Some((out, rest))
}

fn month(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    MONTHS
        .iter()
        .position(|m| *m == lower)
        .map(|i| i as u32 + 1)
}

/// One LIST line in Unix or DOS format; `None` for "total 12" and anything unrecognised.
/// `now` (ms since the epoch) resolves dates without a year.
pub fn parse_unix_list(line: &str, now: i64) -> Option<FileEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.trim().is_empty() {
        return None;
    }
    if line.trim_start().as_bytes().first()?.is_ascii_digit() {
        return parse_dos_list(line, now);
    }
    let all: Vec<&str> = line.split_whitespace().collect();
    let perms = *all.first()?;
    // `starts_with`, not `perms[..1]`: a non-ASCII first token ("итого 12") has no 1-byte prefix.
    if perms.len() < 10 || !perms.starts_with(['-', 'd', 'l', 'b', 'c', 'p', 's']) {
        return None;
    }
    // Find "<size> <Mon> <day> <time|year>" after the permissions.
    let date_at = (2..all.len().saturating_sub(3)).find(|&i| {
        month(all[i]).is_some()
            && all[i + 1]
                .parse::<u32>()
                .is_ok_and(|d| (1..=31).contains(&d))
            && all[i - 1].parse::<u64>().is_ok()
    })?;
    let (_, name) = tokens(line, date_at + 3)?;
    if name.is_empty() {
        return None;
    }
    let type_char = perms.chars().next()?;
    let is_directory = type_char == 'd';
    let is_link = type_char == 'l';
    let name = match name.split_once(" -> ") {
        Some((link, _)) if is_link => link,
        _ => name,
    };
    if name == "." || name == ".." {
        return None;
    }
    let middle = &all[1..date_at - 1];
    let middle: Vec<&str> = match middle {
        [links, rest @ ..] if !rest.is_empty() && links.parse::<u64>().is_ok() => rest.to_vec(),
        other => other.to_vec(),
    };
    let (owner, group) = match middle.as_slice() {
        [] => ("", ""),
        [owner] => (*owner, ""),
        [.., owner, group] => (*owner, *group),
    };
    let raw_date = format!("{} {} {}", all[date_at], all[date_at + 1], all[date_at + 2]);
    let mode = permissions::parse(perms).unwrap_or(0);
    Some(FileEntry {
        name: name.to_owned(),
        is_directory,
        is_link,
        size: if is_directory {
            None
        } else {
            all[date_at - 1].parse().ok()
        },
        modified: parse_list_date(&raw_date, now),
        permissions: with_type(type_char, mode),
        owner: owner.to_owned(),
        group: group.to_owned(),
    })
}

/// "01-05-24  01:15PM  <DIR>  name" or "01-05-24  01:15PM  1234 name" (IIS).
fn parse_dos_list(line: &str, now: i64) -> Option<FileEntry> {
    let (t, name) = tokens(line, 3)?;
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let modified = parse_list_date(&format!("{} {}", t[0], t[1]), now)?;
    let is_directory = t[2].eq_ignore_ascii_case("<DIR>");
    let size = if is_directory {
        None
    } else {
        Some(t[2].parse::<u64>().ok()?)
    };
    Some(FileEntry {
        name: name.to_owned(),
        is_directory,
        is_link: false,
        size,
        modified: Some(modified),
        permissions: String::new(),
        owner: String::new(),
        group: String::new(),
    })
}

fn utc_ms(date: NaiveDate, hour: u32, minute: u32) -> Option<i64> {
    let at = date.and_hms_opt(hour, minute, 0)?;
    Some(Utc.from_utc_datetime(&at).timestamp_millis())
}

/// The raw LIST date: "Jan 05 12:30", "Jan 05 2024" or DOS "01-05-24 12:30PM", as ms since the
/// epoch (UTC). A date without a year is within the last six months: one more than a day in the
/// future means last year.
pub fn parse_list_date(raw: &str, now: i64) -> Option<i64> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if let [mon, day, last] = parts.as_slice() {
        if let Some(month) = month(mon) {
            let day: u32 = day.parse().ok()?;
            if let Some((h, m)) = last.split_once(':') {
                let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
                let this_year = Utc.timestamp_millis_opt(now).single()?.date_naive();
                let mut year = chrono::Datelike::year(&this_year);
                let candidate = utc_ms(NaiveDate::from_ymd_opt(year, month, day)?, h, m)?;
                if candidate > now + 86_400_000 {
                    year -= 1;
                }
                return utc_ms(NaiveDate::from_ymd_opt(year, month, day)?, h, m);
            }
            if last.len() == 4 {
                let year: i32 = last.parse().ok()?;
                return utc_ms(NaiveDate::from_ymd_opt(year, month, day)?, 0, 0);
            }
            return None;
        }
    }
    // DOS: MM-DD-YY[YY] HH:MM[AM|PM] (the AM/PM may be a separate word).
    let (date, time) = match parts.as_slice() {
        [date, time] => (*date, time.to_string()),
        [date, time, ampm] => (*date, format!("{time}{ampm}")),
        _ => return None,
    };
    let d: Vec<&str> = date.split('-').collect();
    let [mo, da, yr] = d.as_slice() else {
        return None;
    };
    if mo.len() != 2 || da.len() != 2 || !(yr.len() == 2 || yr.len() == 4) {
        return None;
    }
    let mut year: i32 = yr.parse().ok()?;
    if yr.len() == 2 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    let upper = time.to_ascii_uppercase();
    let (clock, ampm) = match upper.strip_suffix("PM") {
        Some(c) => (c, Some(true)),
        None => match upper.strip_suffix("AM") {
            Some(c) => (c, Some(false)),
            None => (upper.as_str(), None),
        },
    };
    let (h, m) = clock.trim().split_once(':')?;
    let (mut hour, minute): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    match ampm {
        Some(true) if hour < 12 => hour += 12,
        Some(false) if hour == 12 => hour = 0,
        _ => {}
    }
    utc_ms(
        NaiveDate::from_ymd_opt(year, mo.parse().ok()?, da.parse().ok()?)?,
        hour,
        minute,
    )
}

/// MLSD `modify` / MDTM time: "YYYYMMDDHHMMSS" with optional ".sss", UTC.
pub fn parse_mlsd_time(raw: &str) -> Option<i64> {
    let (main, fraction) = match raw.trim().split_once('.') {
        Some((m, f)) => (m, Some(f)),
        None => (raw.trim(), None),
    };
    if main.len() != 14 || !main.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let at = NaiveDateTime::parse_from_str(main, "%Y%m%d%H%M%S").ok()?;
    let mut ms = Utc.from_utc_datetime(&at).timestamp_millis();
    if let Some(f) = fraction {
        if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits: String = f.chars().chain("000".chars()).take(3).collect();
        ms += digits.parse::<i64>().ok()?;
    }
    Some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn parses_raw_list_dates_like_electron() {
        let now = utc(2026, 10, 14, 12, 0);
        assert_eq!(
            parse_list_date("Mar 05 2024", now),
            Some(utc(2024, 3, 5, 0, 0))
        );
        assert_eq!(
            parse_list_date("Oct 01 09:30", now),
            Some(utc(2026, 10, 1, 9, 30))
        );
        // A future date without a year is last year.
        assert_eq!(
            parse_list_date("Dec 24 18:00", now),
            Some(utc(2025, 12, 24, 18, 0))
        );
        assert_eq!(
            parse_list_date("01-05-24 01:15PM", now),
            Some(utc(2024, 1, 5, 13, 15))
        );
        assert_eq!(
            parse_list_date("01-05-24 12:15AM", now),
            Some(utc(2024, 1, 5, 0, 15))
        );
        assert_eq!(parse_list_date("garbage", now), None);
        assert_eq!(parse_list_date("Foo 05 2024", now), None);
        assert_eq!(parse_list_date("Feb 30 2024", now), None);
    }

    #[test]
    fn parses_mlsd_times() {
        assert_eq!(
            parse_mlsd_time("20240105123000"),
            Some(utc(2024, 1, 5, 12, 30))
        );
        assert_eq!(
            parse_mlsd_time("20240105123000.250"),
            Some(utc(2024, 1, 5, 12, 30) + 250)
        );
        assert_eq!(parse_mlsd_time("2024"), None);
        assert_eq!(parse_mlsd_time("2024010512300x"), None);
    }

    #[test]
    fn parses_mlsd_lines() {
        let f = parse_mlsd(
            "type=file;size=1000;modify=20240105123000;unix.mode=0644;unix.ownername=alex;unix.groupname=staff; my file.txt",
        )
        .unwrap();
        assert_eq!(f.name, "my file.txt");
        assert!(!f.is_directory && !f.is_link);
        assert_eq!(f.size, Some(1000));
        assert_eq!(f.modified, Some(utc(2024, 1, 5, 12, 30)));
        assert_eq!(f.permissions, "-rw-r--r--");
        assert_eq!((f.owner.as_str(), f.group.as_str()), ("alex", "staff"));

        let d = parse_mlsd(
            "Type=dir;Modify=20240105123000;UNIX.mode=755;unix.uid=1000;unix.gid=20; docs",
        )
        .unwrap();
        assert!(d.is_directory);
        assert_eq!(d.size, None);
        assert_eq!(d.permissions, "drwxr-xr-x");
        assert_eq!((d.owner.as_str(), d.group.as_str()), ("1000", "20"));

        let l = parse_mlsd("type=OS.unix=symlink;size=7; link").unwrap();
        assert!(l.is_link && !l.is_directory);
        let l = parse_mlsd("type=OS.unix=slink:/target;size=7; link2").unwrap();
        assert!(l.is_link);

        let bare = parse_mlsd("type=file;size=3; plain").unwrap();
        assert_eq!(bare.permissions, "");
        assert_eq!(bare.modified, None);

        assert!(parse_mlsd("type=cdir;modify=20240105123000; .").is_none());
        assert!(parse_mlsd("type=pdir; ..").is_none());
        assert!(parse_mlsd("no facts here").is_none());
        assert!(parse_mlsd("").is_none());
    }

    #[test]
    fn parses_unix_list_lines() {
        let now = utc(2026, 10, 14, 12, 0);
        let f = parse_unix_list(
            "-rw-r--r--    1 alex     staff        1000 Jan 05 12:30 my  file.txt",
            now,
        )
        .unwrap();
        assert_eq!(f.name, "my  file.txt");
        assert!(!f.is_directory && !f.is_link);
        assert_eq!(f.size, Some(1000));
        assert_eq!(f.modified, Some(utc(2026, 1, 5, 12, 30)));
        assert_eq!(f.permissions, "-rw-r--r--");
        assert_eq!((f.owner.as_str(), f.group.as_str()), ("alex", "staff"));

        let d = parse_unix_list("drwxr-x---   3 alex staff 4096 Mar 05  2024 docs", now).unwrap();
        assert!(d.is_directory);
        assert_eq!(d.size, None);
        assert_eq!(d.modified, Some(utc(2024, 3, 5, 0, 0)));
        assert_eq!(d.permissions, "drwxr-x---");

        let l = parse_unix_list(
            "lrwxrwxrwx 1 alex staff 7 Oct 01 09:30 link -> target dir",
            now,
        )
        .unwrap();
        assert!(l.is_link && !l.is_directory);
        assert_eq!(l.name, "link");

        // No link count, no group (some servers).
        let g = parse_unix_list("-rw-r--r-- ftp 12 Oct 01 09:30 a.txt", now).unwrap();
        assert_eq!(g.name, "a.txt");
        assert_eq!(g.owner, "ftp");
        assert_eq!(g.size, Some(12));

        assert!(parse_unix_list("total 12", now).is_none());
        assert!(parse_unix_list("", now).is_none());
        assert!(parse_unix_list("not a listing line at all", now).is_none());
    }

    #[test]
    fn parses_dos_list_lines() {
        let now = utc(2026, 10, 14, 12, 0);
        let d = parse_unix_list("01-05-24  01:15PM       <DIR>          My Folder", now).unwrap();
        assert!(d.is_directory);
        assert_eq!(d.name, "My Folder");
        assert_eq!(d.modified, Some(utc(2024, 1, 5, 13, 15)));
        assert_eq!(d.size, None);
        let f = parse_unix_list("01-05-2024  09:00AM             1234 report.txt", now).unwrap();
        assert!(!f.is_directory);
        assert_eq!(f.size, Some(1234));
        assert_eq!(f.name, "report.txt");
        assert_eq!(f.modified, Some(utc(2024, 1, 5, 9, 0)));
    }

    #[test]
    fn non_ascii_first_tokens_are_skipped_not_panicking() {
        let now = utc(2026, 10, 14, 12, 0);
        // Russian, Chinese and Greek "total" lines, and a long multi-byte first token.
        for line in [
            "итого 12",
            "合計 12",
            "σύνολο 8",
            "éééééééééé 1 a b 1 Jan 05 12:30 x",
            "Ωrwxr-xr-x 1 a b 1 Jan 05 12:30 x",
        ] {
            assert!(parse_unix_list(line, now).is_none(), "{line}");
        }
        // A non-ASCII name after a normal prefix still parses.
        let f = parse_unix_list("-rw-r--r-- 1 a b 5 Jan 05 12:30 файл.txt", now).unwrap();
        assert_eq!(f.name, "файл.txt");
    }
}
