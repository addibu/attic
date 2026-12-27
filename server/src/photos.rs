//! The date taken, read from photos and videos. It orders the Photos page.
//! It is the camera's time, with no time zone: saved as if it were universal time, and shown the same way.
use crate::{Result, State, items};
use rusqlite::params;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const BATCH: usize = 40;
const HEAD: u64 = 2_000_000;

/// Reads a few files not looked at yet. Returns true if some are left.
pub fn tick(state: &State) -> Result<bool> {
    let todo: Vec<(String, String)> = state
        .db()
        .prepare_cached(
            "SELECT DISTINCT content, name FROM items WHERE folder = 0 AND content NOT IN (SELECT content FROM photos)
             AND (name LIKE '%.jpg' OR name LIKE '%.jpeg' OR name LIKE '%.heic' OR name LIKE '%.mov' OR name LIKE '%.mp4' OR name LIKE '%.m4v') LIMIT ?",
        )?
        .query_map([BATCH as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut found = false;
    for (id, name) in &todo {
        let video = !name.to_ascii_lowercase().ends_with('g') && !name.to_ascii_lowercase().ends_with(".heic");
        // Not on disk: kept elsewhere, or not here yet. We don't fetch it just for this.
        let taken = read(&items::path_of(&state.dir, id), video);
        found |= taken.is_some();
        state.db().execute("INSERT OR IGNORE INTO photos VALUES (?, ?)", params![id, taken])?;
    }
    if found {
        state.touch();
    }
    Ok(todo.len() == BATCH)
}
fn read(path: &Path, video: bool) -> Option<i64> {
    let mut f = fs::File::open(path).ok()?;
    let mut head = vec![];
    f.by_ref().take(HEAD).read_to_end(&mut head).ok()?;
    if !video {
        return exif(&head);
    }
    movie(&head).or_else(|| {
        // Phones often write it at the end.
        let size = f.metadata().ok()?.len();
        f.seek(SeekFrom::Start(size.saturating_sub(HEAD))).ok()?;
        let mut tail = vec![];
        f.take(HEAD).read_to_end(&mut tail).ok()?;
        movie(&tail)
    })
}
fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}
/// JPEG and HEIC carry the same block, announced by "Exif".
fn exif(bytes: &[u8]) -> Option<i64> {
    let mut from = 0;
    while let Some(at) = find(&bytes[from..], b"Exif\0\0") {
        from += at + 6;
        if let Some(d) = tiff(&bytes[from..]) {
            return Some(d);
        }
    }
    None
}
fn tiff(b: &[u8]) -> Option<i64> {
    let little = match b.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let int = |at: usize, len: usize| -> Option<usize> {
        let part = b.get(at..at.checked_add(len)?)?;
        let sum = |s: usize, x: &u8| (s << 8) | usize::from(*x);
        Some(if little { part.iter().rev().fold(0, sum) } else { part.iter().fold(0, sum) })
    };
    // A tag: number, kind, count, then the value or where to find it.
    let tag = |dir: usize, wanted: usize| -> Option<usize> { (0..int(dir, 2)?.min(500)).map(|n| dir + 2 + n * 12).find(|at| int(*at, 2) == Some(wanted)).and_then(|at| int(at + 8, 4)) };
    let text = |at: usize| -> Option<i64> { date(std::str::from_utf8(b.get(at..at.checked_add(19)?)?).ok()?) };
    let first = int(4, 4)?;
    let more = tag(first, 0x8769);
    more.and_then(|d| tag(d, 0x9003).and_then(text).or_else(|| tag(d, 0x9004).and_then(text))).or_else(|| tag(first, 0x0132).and_then(text))
}
/// `2026:08:14 10:22:33`
fn date(t: &str) -> Option<i64> {
    let n: Vec<i64> = t.split([':', ' ']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, m, d, h, min, s] = n[..] else { return None };
    if !(1900..2200).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || min > 59 || s > 60 {
        return None;
    }
    // Days since 1970 (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days * 86_400 + h * 3600 + min * 60 + s) * 1000)
}
/// MP4 and QuickTime: seconds since 1904, in the "mvhd" block.
fn movie(bytes: &[u8]) -> Option<i64> {
    let at = find(bytes, b"mvhd")? + 4;
    let b = &bytes[at..];
    let secs = match b.first()? {
        0 => i64::from(u32::from_be_bytes(b.get(4..8)?.try_into().ok()?)),
        1 => i64::try_from(u64::from_be_bytes(b.get(4..12)?.try_into().ok()?)).ok()?,
        _ => return None,
    };
    let since = secs.checked_sub(2_082_844_800)?;
    // Zero, or an absurd date: the camera did not know it.
    (since > 0 && since < 7_258_118_400).then_some(since * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_come_out_of_photos_and_movies() {
        assert_eq!(date("1970:01:01 00:00:01"), Some(1000));
        assert_eq!(date("2024:02:29 12:00:00"), Some(1_709_208_000_000));
        assert_eq!(date("0000:00:00 00:00:00"), None);
        assert_eq!(date("    :  :     :  :  "), None);
        for little in [true, false] {
            let n = |v: u32, len: usize| { let b = v.to_be_bytes()[4 - len..].to_vec(); if little { b.into_iter().rev().collect() } else { b } };
            let mut t = if little { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
            t.extend(n(8, 4)); // first directory
            t.extend(n(1, 2));
            for (v, l) in [(0x8769, 2), (4, 2), (1, 4), (26, 4), (0, 4)] { t.extend(n(v, l)); }
            t.extend(n(1, 2)); // at 26
            for (v, l) in [(0x9003, 2), (2, 2), (20, 4), (44, 4), (0, 4)] { t.extend(n(v, l)); }
            t.extend(b"2020:09:13 12:26:40\0");
            let file = [b"....Exif\0\0none Exif\0\0".to_vec(), t.clone()].concat();
            assert_eq!(exif(&file), Some(1_600_000_000_000));
            for cut in 0..file.len() { exif(&file[..cut]); }
        }
        let mut m = b"xxmvhd\0\0\0\0".to_vec();
        m.extend((1_600_000_000u32 + 2_082_844_800).to_be_bytes());
        assert_eq!(movie(&m), Some(1_600_000_000_000));
        assert_eq!(movie(b"mvhd\0\0\0\0\0\0\0\0"), None);
    }
}
