//! Where the master's trades come from, as saved.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use domain::master_file::{AccountCode, FileKind, Layout, usual_layouts};
use domain::mirroring::Segment;
use jiff::civil::Date;
use serde_json::{Value, json};

/// The saved settings of one kind of file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Source {
    pub kind: FileKind,
    pub is_on: bool,
    pub account: AccountCode,
    pub folder: String,
    pub count_from: Date,
    pub segments: BTreeSet<Segment>,
    /// Only columns that a person changed.
    pub changed_layouts: BTreeMap<Segment, Vec<Layout>>,
    /// Another one when the files must be read again from the start: another account, other columns. Given when the
    /// source is saved.
    pub count_no: i64,
    pub version: i64,
}

impl Source {
    /// How the lines of a segment are written: the changed columns, else the usual ones. Empty without a sample.
    pub fn layouts(&self, segment: Segment) -> Vec<Layout> {
        self.changed_layouts.get(&segment).cloned().unwrap_or_else(|| usual_layouts(self.kind, segment))
    }

    pub fn folder(&self) -> &Path {
        Path::new(&self.folder)
    }

    /// Whether files read for `self` can still be counted for `other`.
    pub fn reads_the_same_as(&self, other: &Source) -> bool {
        self.account == other.account && self.changed_layouts == other.changed_layouts
    }

    /// Whether the files give the same trades as before, once they are read.
    pub fn counts_the_same_as(&self, other: &Source) -> bool {
        self.reads_the_same_as(other)
            && self.folder == other.folder
            && self.count_from == other.count_from
            && self.segments == other.segments
    }

    /// For the record of actions.
    pub fn visible(&self) -> Value {
        json!({
            "files": self.kind.words(),
            "on": self.is_on,
            "account": self.account.as_str(),
            "folder": self.folder,
            "count_from": self.count_from,
            "segments": self.segments.iter().map(|segment| segment.words()).collect::<Vec<_>>(),
            "changed_columns": self.changed_layouts.iter().map(|(segment, layouts)| (segment.words(), json!(layouts)))
                .collect::<BTreeMap<_, _>>(),
        })
    }
}

/// "XTS, NSE F&O".
pub(super) fn file_words(kind: FileKind, segment: Segment) -> String {
    format!("{}, {}", kind.words(), segment.words())
}
