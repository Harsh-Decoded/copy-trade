//! The files that the app makes itself and deletes again after the days of the settings (rule 24): one app log and one
//! database log a day, and the Excel files of the reports. A file is known by its exact name, so nothing else in a
//! folder is ever counted or touched.

use std::path::{Path, PathBuf};

use domain::daily::first_day_kept;
use jiff::civil::Date;
use serde::Serialize;

/// How the names of the two logs start and end around the day.
const APP_LOG: (&str, &str) = ("app.", ".log");
const DATABASE_LOG: (&str, &str) = ("postgresql-", ".log");
/// The database writes its log into this folder of the log folder.
const DATABASE_LOG_FOLDER: &str = "database";

/// What there is now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct OldFiles {
    pub logs: usize,
    pub reports: usize,
    pub bytes: u64,
    pub oldest: Option<Date>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Log,
    Report,
}

#[derive(Debug)]
struct OwnFile {
    path: PathBuf,
    kind: Kind,
    day: Date,
    bytes: u64,
}

/// Where the app's own files are.
#[derive(Debug, Clone)]
pub struct Places {
    pub logs: PathBuf,
    /// The usual folder, and the one of the settings when it is another. A report goes to the usual one while the other
    /// is away.
    pub reports: Vec<PathBuf>,
}

/// The day in the name of an Excel report, such as "2026-12-28 report TEST.xlsx".
fn report_day(name: &str) -> Option<Date> {
    [" report TEST.xlsx", " report LIVE.xlsx"].into_iter().find_map(|end| day_between(name, ("", end)))
}

fn day_between(name: &str, (start, end): (&str, &str)) -> Option<Date> {
    name.strip_prefix(start)?.strip_suffix(end)?.parse().ok()
}

/// The files of one folder whose name gives a day. A folder that is not there holds none.
fn dated(folder: &Path, kind: Kind, day_of: impl Fn(&str) -> Option<Date>, found: &mut Vec<OwnFile>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    found.extend(entries.flatten().filter_map(|entry| {
        let day = day_of(entry.file_name().to_str()?)?;
        let is_a_file = entry.file_type().ok()?.is_file();
        let bytes = entry.metadata().ok()?.len();
        is_a_file.then(|| OwnFile { path: entry.path(), kind, day, bytes })
    }));
}

fn own_files(places: &Places) -> Vec<OwnFile> {
    let mut found = Vec::new();
    dated(&places.logs, Kind::Log, |name| day_between(name, APP_LOG), &mut found);
    let database_logs = places.logs.join(DATABASE_LOG_FOLDER);
    dated(&database_logs, Kind::Log, |name| day_between(name, DATABASE_LOG), &mut found);
    for reports in &places.reports {
        dated(reports, Kind::Report, report_day, &mut found);
    }
    found
}

pub fn count(places: &Places) -> OldFiles {
    own_files(places).iter().fold(OldFiles::default(), |mut all, file| {
        match file.kind {
            Kind::Log => all.logs += 1,
            Kind::Report => all.reports += 1,
        }
        all.bytes += file.bytes;
        all.oldest = Some(all.oldest.map_or(file.day, |oldest| oldest.min(file.day)));
        all
    })
}

/// The logs from a day on, for the problem file: their names and where they are, the oldest first.
pub(crate) fn logs_since(logs: &Path, from: Date) -> Vec<(String, PathBuf)> {
    let places = Places { logs: logs.to_owned(), reports: Vec::new() };
    let mut files = own_files(&places);
    files.retain(|file| file.kind == Kind::Log && file.day >= from);
    files.sort_by_key(|file| file.day);
    let named = |file: OwnFile| Some((file.path.file_name()?.to_str()?.to_owned(), file.path));
    files.into_iter().filter_map(named).collect()
}

/// What a clean-up did.
#[derive(Debug, Default)]
pub struct Deleted {
    pub files: usize,
    /// The files that stayed, with the reason.
    pub stayed: Vec<(PathBuf, std::io::Error)>,
}

/// Deletes the own files older than `keep_days` before `today`.
pub fn delete(places: &Places, today: Date, keep_days: i32) -> Deleted {
    let first = first_day_kept(today, keep_days);
    let mut deleted = Deleted::default();
    for file in own_files(places).into_iter().filter(|file| file.day < first) {
        match std::fs::remove_file(&file.path) {
            Ok(()) => deleted.files += 1,
            Err(e) => deleted.stayed.push((file.path, e)),
        }
    }
    deleted
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use uuid::Uuid;

    use super::*;

    fn places() -> Places {
        let root = std::env::temp_dir().join(format!("old files {}", Uuid::new_v4().simple()));
        let places = Places { logs: root.join("logs"), reports: vec![root.join("reports"), root.join("chosen")] };
        std::fs::create_dir_all(places.logs.join("database")).unwrap();
        for reports in &places.reports {
            std::fs::create_dir_all(reports).unwrap();
        }
        places
    }

    fn write(folder: &Path, names: &[&str]) {
        for name in names {
            std::fs::write(folder.join(name), "12345").unwrap();
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap().flatten().filter(|entry| entry.path().is_file());
        let mut names: Vec<_> = entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn rule_24_only_the_apps_own_files_are_deleted_and_only_the_old_ones() {
        let places = places();
        write(&places.logs, &["app.2026-11-27.log", "app.2026-11-28.log", "app.2026-12-28.log", "notes.txt"]);
        write(&places.logs, &["app.2026-01-01.log.bak", "my app.2026-01-01.log"]);
        write(&places.logs.join("database"), &["postgresql-2026-01-01.log", "pg_ctl.log", "initdb.log"]);
        let office = ["2026-01-02 report of the auditor.xlsx", "accounts 2020.xlsx"];
        let [usual, chosen] = &places.reports[..] else { unreachable!() };
        write(chosen, &office);
        write(chosen, &["2026-01-02 report TEST.xlsx", "2026-12-28 report LIVE.xlsx"]);
        write(usual, &["2026-01-05 report TEST.xlsx"]);

        let before = count(&places);
        assert_eq!((before.logs, before.reports, before.bytes), (4, 3, 35));
        assert_eq!(before.oldest, Some(date(2026, 1, 1)));

        let deleted = delete(&places, date(2026, 12, 28), 30);
        assert_eq!(deleted.files, 4);
        assert!(deleted.stayed.is_empty());
        let logs = [
            "app.2026-01-01.log.bak",
            "app.2026-11-28.log",
            "app.2026-12-28.log",
            "my app.2026-01-01.log",
            "notes.txt",
        ];
        assert_eq!(names(&places.logs), logs);
        assert_eq!(names(&places.logs.join("database")), ["initdb.log", "pg_ctl.log"]);
        assert_eq!(names(chosen), [office[0], "2026-12-28 report LIVE.xlsx", office[1]]);
        assert_eq!(names(usual), Vec::<String>::new());
        std::fs::remove_dir_all(places.logs.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_there_holds_nothing() {
        let nowhere = PathBuf::from("/nowhere at all");
        let places = Places { logs: nowhere.clone(), reports: vec![nowhere] };
        assert_eq!(count(&places), OldFiles::default());
        assert_eq!(delete(&places, date(2026, 12, 28), 30).files, 0);
    }
}
