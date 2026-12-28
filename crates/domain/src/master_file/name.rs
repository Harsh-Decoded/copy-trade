//! Which file holds the trades of a day.

use std::path::PathBuf;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::mirroring::Segment;

/// The two kinds of trade file. Each has its own folder, account code and columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Xts,
    Gets,
}

impl FileKind {
    pub const ALL: [FileKind; 2] = [FileKind::Xts, FileKind::Gets];

    pub const fn words(self) -> &'static str {
        match self {
            FileKind::Xts => "XTS",
            FileKind::Gets => "GETS",
        }
    }
}

/// The file of `day` under the folder a person chose, as path parts: the folder of the segment, then the name.
pub fn file_of_day(kind: FileKind, segment: Segment, day: Date) -> PathBuf {
    let (folders, name): (&[&str], String) = match kind {
        FileKind::Xts => {
            let folder: &[&str] = match segment {
                Segment::NseFo => &["NSEFO"],
                Segment::BseFo => &["BSEFO"],
                Segment::NseCash => &["NSECM"],
                Segment::BseCash => &["BSECM"],
            };
            (folder, day.strftime("%d%m%Y_Trade.txt").to_string())
        }
        FileKind::Gets => {
            let folder: &[&str] = match segment {
                Segment::NseFo => &["NSE", "FO"],
                Segment::BseFo => &["BSE", "FO"],
                Segment::NseCash => &["NSE", "EQ"],
                Segment::BseCash => &["BSE", "EQ"],
            };
            (folder, day.strftime("%m%dAUTOTRD.txt").to_string())
        }
    };
    folders.iter().collect::<PathBuf>().join(name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use jiff::civil::date;

    use super::*;

    #[test]
    fn the_name_carries_the_day() {
        let day = date(2026, 12, 8);
        assert_eq!(file_of_day(FileKind::Xts, Segment::NseCash, day), Path::new("NSECM").join("08122026_Trade.txt"));
        assert_eq!(
            file_of_day(FileKind::Gets, Segment::BseFo, day),
            Path::new("BSE").join("FO").join("1208AUTOTRD.txt")
        );
    }
}
