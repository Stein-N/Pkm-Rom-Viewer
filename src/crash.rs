//! Keeps a file with everything that went wrong, so that people can send it along
//! with a report. It stays on the computer.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// A longer file starts anew.
const LONGEST: u64 = 256 << 10;

/// Place of the file, next to the settings
pub fn file(settings: &Path) -> PathBuf {
    settings.with_file_name("Fehler.txt")
}

/// "2026-12-29 18:05:09 UTC" from the seconds since 1970
fn date(seconds: u64) -> String {
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Counted from March on, so that the leap day comes last
    let z = days + 719_468;
    let (era, day) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (d, m) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let y = year + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rest / 3600, rest / 60 % 60, rest % 60)
}

/// Adds an entry. That it cannot be written must not cause more trouble.
pub fn note(file: &Path, text: &str) {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let anew = std::fs::metadata(file).is_ok_and(|m| m.len() > LONGEST);
    let _ = file.parent().map(std::fs::create_dir_all);
    let open = std::fs::OpenOptions::new().create(true).write(true).append(!anew).truncate(anew).open(file);
    let _ = open.and_then(|mut f| writeln!(f, "{} · {} · {text}\n", date(now), env!("CARGO_PKG_VERSION")));
}

/// From now on, every failure of the program itself ends up in the file.
pub fn watch(file: PathBuf) {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        note(&file, &format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        usual(info);
    }));
}

/// What a caught panic says
pub fn message(e: &(dyn std::any::Any + Send)) -> &str {
    e.downcast_ref::<String>().map(String::as_str).or(e.downcast_ref::<&str>().copied()).unwrap_or("unbekannter Fehler")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_those_of_the_calendar() {
        assert_eq!(date(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(date(951_782_399), "2000-02-28 23:59:59 UTC");
        assert_eq!(date(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(date(1_798_567_509), "2026-12-29 18:05:09 UTC");
    }

    #[test]
    fn entries_are_added_until_the_file_is_long() {
        let dir = std::env::temp_dir().join(format!("pkm-crash-{}", std::process::id()));
        let f = file(&dir.join("settings.json"));
        note(&f, "eins");
        note(&f, "zwei");
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("eins") && text.contains("zwei") && text.contains(env!("CARGO_PKG_VERSION")));
        note(&f, &"x".repeat(LONGEST as usize));
        note(&f, "drei");
        assert!(std::fs::read_to_string(&f).unwrap().ends_with("drei\n\n") && std::fs::metadata(&f).unwrap().len() < 200);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
