//! "What changed in each version": the CHANGELOG of the repository, built into the app.

use std::sync::LazyLock;

use jiff::civil::Date;
use serde::Serialize;

/// One version of the CHANGELOG.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    /// None for what comes with the next version.
    pub version: Option<String>,
    pub day: Option<Date>,
    pub groups: Vec<Group>,
}

/// Such as "Added" with its points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    pub title: String,
    pub points: Vec<String>,
}

/// Newest first.
pub fn versions() -> &'static [Version] {
    static VERSIONS: LazyLock<Vec<Version>> = LazyLock::new(|| read(include_str!("../../../../CHANGELOG")));
    &VERSIONS
}

fn read(text: &str) -> Vec<Version> {
    let mut versions: Vec<Version> = Vec::new();
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            let (version, day) = title.split_once(" - ").unwrap_or((title, ""));
            let day: Option<Date> = day.trim().parse().ok();
            versions.push(Version { version: day.map(|_| version.trim().to_owned()), day, groups: Vec::new() });
            continue;
        }
        let Some(version) = versions.last_mut() else { continue };
        if let Some(title) = line.strip_prefix("### ") {
            version.groups.push(Group { title: title.trim().to_owned(), points: Vec::new() });
            continue;
        }
        let Some(group) = version.groups.last_mut() else { continue };
        if let Some(point) = line.strip_prefix("- ") {
            group.points.push(point.trim().to_owned());
        } else if let (Some(point), more) = (group.points.last_mut(), line.trim())
            && !more.is_empty()
        {
            point.push(' ');
            point.push_str(more);
        }
    }
    versions
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn rule_39_the_changes_are_read_version_by_version() {
        let text = "CHANGELOG (words)\n\n## Unreleased\n### Added\n- One\n  goes on.\n- Two\n### Fixed\n- Three\n\n\
                    ## 0.1.0 - 2026-12-28\n### Added\n- Four\n";
        let group = |title: &str, points: &[&str]| Group {
            title: title.into(),
            points: points.iter().map(|p| (*p).into()).collect(),
        };
        let next = Version {
            version: None,
            day: None,
            groups: vec![group("Added", &["One goes on.", "Two"]), group("Fixed", &["Three"])],
        };
        let first = Version {
            version: Some("0.1.0".into()),
            day: Some(date(2026, 12, 28)),
            groups: vec![group("Added", &["Four"])],
        };
        assert_eq!(read(text), [next, first]);
    }

    #[test]
    fn the_changelog_of_the_app_can_be_read() {
        let versions = versions();
        assert!(versions.iter().any(|version| version.version.as_deref() == Some("0.1.0")));
        for version in versions {
            assert!(!version.groups.is_empty() || version.version.is_none(), "{version:?}");
            assert!(version.groups.iter().all(|group| !group.points.is_empty()), "{version:?}");
        }
    }
}
