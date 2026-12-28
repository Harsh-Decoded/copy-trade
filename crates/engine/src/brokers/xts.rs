//! XTS by Symphony Fintech (docs/xts/XTS_NOTES.txt): the Interactive API of a log in ([`interactive`]), and the Market
//! Data API: its calls ([`rest`]), its contract list ([`contracts`]), its price messages ([`quotes`]) and its price stream ([`socket`]). What the documents
//! leave unclear is marked UNVERIFIED.
//!
//! Market Data is read from XTS's JSON server (/apimarketdata), not the binary one (/apibinarymarketdata), which sends
//! prices only as binary packets.

use domain::mirroring::Segment;

pub mod contracts;
pub mod interactive;
pub mod quotes;
pub mod rest;
pub mod socket;

/// The Market Data API's path on the server.
pub const API_PATH: &str = "/apimarketdata";

/// The segments the app reads.
pub const SEGMENTS: [Segment; 4] = [Segment::NseFo, Segment::BseFo, Segment::NseCash, Segment::BseCash];

/// The number XTS gives a segment.
pub const fn segment_code(segment: Segment) -> u16 {
    match segment {
        Segment::NseCash => 1,
        Segment::NseFo => 2,
        Segment::BseCash => 11,
        Segment::BseFo => 12,
    }
}

/// The name XTS gives a segment.
pub const fn segment_name(segment: Segment) -> &'static str {
    match segment {
        Segment::NseCash => "NSECM",
        Segment::NseFo => "NSEFO",
        Segment::BseCash => "BSECM",
        Segment::BseFo => "BSEFO",
    }
}

pub fn segment_from_code(code: u16) -> Option<Segment> {
    SEGMENTS.into_iter().find(|segment| segment_code(*segment) == code)
}

pub fn segment_from_name(name: &str) -> Option<Segment> {
    SEGMENTS.into_iter().find(|segment| segment_name(*segment) == name)
}

/// One instrument as XTS addresses it for quotes and subscriptions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstrumentRef {
    pub segment: Segment,
    pub instrument_id: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_have_the_numbers_and_names_of_the_xts_documents() {
        let table: Vec<_> = SEGMENTS.iter().map(|s| (segment_name(*s), segment_code(*s))).collect();
        assert_eq!(table, [("NSEFO", 2), ("BSEFO", 12), ("NSECM", 1), ("BSECM", 11)]);
        assert_eq!(segment_from_code(11), Some(Segment::BseCash));
        assert_eq!(segment_from_name("NSEFO"), Some(Segment::NseFo));
        assert_eq!(segment_from_name("NSECD"), None, "currency is not read");
    }
}
