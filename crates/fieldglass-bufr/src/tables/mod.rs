//! Tables B, C and D, and the code and flag tables.
//!
//! Every lookup takes a [`Descriptor`], which converts to and from the
//! `FXXYYY` number the WMO tables and eccodes key entries by: `12101` is
//! 0 12 101 and `301001` is 3 01 001.
//!
//! # Master table versions
//!
//! Section 1 of a message names the master table version it was encoded
//! with, and the Table B and Table D lookups take it. The latest tables ship
//! whole. An entry that an older version defines differently, or that an
//! older version has and the latest lacks, is held again with the versions it
//! applies to, so a message reads with the definitions it was written with.
//! An entry an older version doesn't define reads with the latest's
//! definition: the tables record how entries changed, not when each was
//! added.
//!
//! The tables were built from the versions `master_table_versions` lists:
//! 2, 6, and 13 to the latest. Every lookup reads a message with the version
//! `master_table_version_used` gives for the one it names: that version when
//! it is in the list, the next one up in the list when it isn't, and the
//! latest for a version newer than that. A reader reports both, so a host
//! can say when they differ.
//!
//! "Defines differently" means what changes a decoded value, or the unit it
//! is in: the scale, reference value or width of a Table B entry, its
//! `ValueKind` (Table C's operators 2 01, 2 02 and 2 07 leave code tables,
//! flag tables and characters alone), and a unit that means something else
//! (`J m-2` against `W m-2`). A name only reworded, or a unit only respelled
//! (`/m` and `m-1`), is not a change, and the lookup gives the latest's
//! wording. A descriptor that once named another element keeps that
//! element's name at the versions that had it.
//!
//! The Table C operator list and the code and flag tables are the latest
//! version's for every message.

#[cfg(feature = "wmo-tables")]
mod tables_eccodes;
#[cfg(feature = "wmo-tables")]
mod tables_wmo;

#[cfg(feature = "code-tables")]
mod tables_code_flag;

pub use crate::descriptor::Descriptor;
#[cfg(feature = "wmo-tables")]
use crate::descriptor::d;

/// The master table version the lookups read a message with when it names
/// `named`.
///
/// `named` itself when the tables were built from it (see
/// [`master_table_versions`]). Otherwise the next version up that they were
/// built from, and the latest for a version newer than the latest. So 7 to
/// 12 read as 13, which is what eccodes does too: its definitions for 7 to
/// 12 are links to 13's.
///
/// For 0, 1, 3, 4 and 5 this is more permissive than eccodes, which has no
/// tables for them and refuses such a message. No table of any version was
/// written for them either, so the next version up (2 or 6) is the nearest
/// definition there is, and reading with it, and saying so, serves the user
/// better than a refusal. A reader reports `named` and this version both,
/// and a host shows a note when they differ (ADR-0020 decision 2).
///
/// Every older definition the tables hold covers a run of versions that
/// starts just above a version they were built from, so `element` and
/// `sequence` answer for `named` exactly as they do for this version.
#[cfg(feature = "wmo-tables")]
pub fn master_table_version_used(named: u8) -> u8 {
    let known = master_table_versions();
    known
        .iter()
        .copied()
        .find(|&version| version >= named)
        .unwrap_or(LATEST_MASTER_TABLE_VERSION)
}

/// The newest master table version these tables hold.
#[cfg(feature = "wmo-tables")]
pub const LATEST_MASTER_TABLE_VERSION: u8 = tables_wmo::LATEST_MASTER_TABLE_VERSION;

/// Every master table version the tables were built from, ascending. The
/// last is [`LATEST_MASTER_TABLE_VERSION`].
///
/// A version missing from the list has no tables of its own here; see
/// [`master_table_version_used`] for the version a lookup reads it with.
#[cfg(feature = "wmo-tables")]
pub fn master_table_versions() -> &'static [u8] {
    tables_wmo::MASTER_TABLE_VERSIONS
}

/// What kind of value a Table B element holds.
#[cfg(feature = "wmo-tables")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ValueKind {
    /// A number: the stored integer plus the reference value, divided by ten
    /// to the power of the scale.
    Numeric,
    /// A code figure, whose meaning is in the element's code table.
    CodeTable,
    /// A set of flags, one bit each, as the element's flag table defines them.
    FlagTable,
    /// Text, in CCITT IA5, one character per eight bits of width.
    Character,
}

/// One Table B element: what a descriptor `0 XX YYY` names and how to read
/// its value.
#[cfg(feature = "wmo-tables")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Element {
    descriptor: Descriptor,
    kind: ValueKind,
    scale: i8,
    reference: i32,
    width: u16,
    name: &'static str,
    unit: &'static str,
}

#[cfg(feature = "wmo-tables")]
impl Element {
    /// The descriptor.
    pub fn descriptor(&self) -> Descriptor {
        self.descriptor
    }

    /// The element's name, as the table words it.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The unit, as the table spells it: `K`, `m s-1`, `Code table`,
    /// `CCITT IA5`.
    pub fn unit(&self) -> &'static str {
        self.unit
    }

    /// What kind of value the element holds.
    pub fn kind(&self) -> ValueKind {
        self.kind
    }

    /// The power of ten the stored value is divided by.
    pub fn scale(&self) -> i32 {
        i32::from(self.scale)
    }

    /// The reference value, added to the stored integer before scaling.
    pub fn reference(&self) -> i64 {
        i64::from(self.reference)
    }

    /// The data width in bits.
    pub fn width(&self) -> u32 {
        u32::from(self.width)
    }
}

/// Shorthand for the generated Table B rows.
#[cfg(feature = "wmo-tables")]
const fn e(
    descriptor: u32,
    kind: ValueKind,
    scale: i8,
    reference: i32,
    width: u16,
    name: &'static str,
    unit: &'static str,
) -> Element {
    Element {
        descriptor: d(descriptor),
        kind,
        scale,
        reference,
        width,
        name,
        unit,
    }
}

/// The Table B element `descriptor` names, as master table version
/// `master_table_version` defines it.
///
/// `None` when neither that version nor the latest defines it: a local
/// descriptor (class 48 to 63, or entry 192 to 255), or an entry the latest
/// no longer has and that version didn't have either. A version the tables
/// weren't built from reads as [`master_table_version_used`] gives.
#[cfg(feature = "wmo-tables")]
pub fn element(descriptor: Descriptor, master_table_version: u8) -> Option<&'static Element> {
    // Versions 2 to 30 come from eccodes' copies, 31 on from the WMO's. Each
    // file is sorted by descriptor, and no two ranges overlap.
    for older in [tables_eccodes::OLDER_ELEMENTS, tables_wmo::OLDER_ELEMENTS] {
        let start = older.partition_point(|(_, _, e)| e.descriptor < descriptor);
        for (first, last, element) in &older[start..] {
            if element.descriptor != descriptor {
                break;
            }
            if (*first..=*last).contains(&master_table_version) {
                return Some(element);
            }
        }
    }
    let latest = tables_wmo::ELEMENTS;
    latest
        .binary_search_by_key(&descriptor, |e| e.descriptor)
        .ok()
        .map(|i| &latest[i])
}

/// The members of the Table D sequence `descriptor` names, in order, as
/// master table version `master_table_version` defines it.
///
/// A member may itself be a sequence, a replication or an operator; this is
/// one level of the expansion. `None` when neither that version nor the
/// latest defines the sequence. A version the tables weren't built from
/// reads as [`master_table_version_used`] gives.
#[cfg(feature = "wmo-tables")]
pub fn sequence(descriptor: Descriptor, master_table_version: u8) -> Option<&'static [Descriptor]> {
    let descriptor = descriptor.fxxyyy();
    for older in [tables_eccodes::OLDER_SEQUENCES, tables_wmo::OLDER_SEQUENCES] {
        let start = older.partition_point(|(_, _, d, _)| *d < descriptor);
        for (first, last, d, members) in &older[start..] {
            if *d != descriptor {
                break;
            }
            if (*first..=*last).contains(&master_table_version) {
                return Some(members);
            }
        }
    }
    let latest = tables_wmo::SEQUENCES;
    latest
        .binary_search_by_key(&descriptor, |(d, _)| *d)
        .ok()
        .map(|i| latest[i].1)
}

/// One Table C operator.
#[cfg(feature = "wmo-tables")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Operator {
    x: u8,
    y: Option<u16>,
    name: &'static str,
}

#[cfg(feature = "wmo-tables")]
impl Operator {
    /// The `XX` of `2 XX YYY`, which says what the operator does.
    pub fn x(&self) -> u8 {
        self.x
    }

    /// The `YYY` this entry is for, or `None` when Table C writes it as
    /// `YYY`: the operand, such as the bits 2 01 adds to a width.
    pub fn y(&self) -> Option<u16> {
        self.y
    }

    /// The operator's name, as Table C words it.
    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// Shorthand for the generated Table C rows.
#[cfg(feature = "wmo-tables")]
const fn op(x: u8, y: Option<u16>, name: &'static str) -> Operator {
    Operator { x, y, name }
}

/// Every Table C operator, in table order.
#[cfg(feature = "wmo-tables")]
pub fn operators() -> &'static [Operator] {
    tables_wmo::OPERATORS
}

/// The Table C operator `descriptor` (`2 XX YYY`) is, if Table C has it.
///
/// An entry for this exact `YYY` (2 22 000) comes before one written `YYY`
/// (2 01 YYY). `None` for a descriptor that isn't `F` = 2, and for an
/// operator Table C doesn't list.
#[cfg(feature = "wmo-tables")]
pub fn operator(descriptor: Descriptor) -> Option<&'static Operator> {
    if descriptor.f() != 2 {
        return None;
    }
    find_operator(tables_wmo::OPERATORS, descriptor)
}

/// [`operator`] over any list, so the precedence can be tested on a list
/// that has both kinds of row for one `XX`. Table C at v47 has none (the
/// generator fails if a release does), so the shipped list can't show it.
#[cfg(feature = "wmo-tables")]
fn find_operator(all: &[Operator], descriptor: Descriptor) -> Option<&Operator> {
    let (x, y) = (descriptor.x(), u16::from(descriptor.y()));
    all.iter()
        .find(|op| op.x == x && op.y == Some(y))
        .or_else(|| all.iter().find(|op| op.x == x && op.y.is_none()))
}

/// Which values a code or flag table entry is for.
#[cfg(feature = "code-tables")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Figure {
    /// A code table entry for the code figures `first` to `last`, inclusive.
    /// Most are one figure; a range is usually reserved space.
    #[non_exhaustive]
    Code {
        /// The first code figure.
        first: u32,
        /// The last code figure, the same as `first` for one figure.
        last: u32,
    },
    /// A flag table entry for bits `first` to `last`, inclusive. Bit 1 is
    /// the most significant bit of the element's width.
    #[non_exhaustive]
    Bits {
        /// The first bit.
        first: u8,
        /// The last bit, the same as `first` for one bit.
        last: u8,
    },
    /// A flag table entry for when all of the element's bits are set, which
    /// the table writes as `All N` for an `N`-bit element. It is the missing
    /// value.
    AllBits(u8),
    /// A heading with no figure of its own, which groups the entries after
    /// it. 0 20 105's two headings say which of its two sets of meanings
    /// applies.
    Heading,
}

/// One entry of a code or flag table.
#[cfg(feature = "code-tables")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CodeEntry {
    figure: Figure,
    name: &'static str,
    qualifiers: &'static [&'static str],
}

#[cfg(feature = "code-tables")]
impl CodeEntry {
    /// Which values the entry is for.
    pub fn figure(&self) -> Figure {
        self.figure
    }

    /// What the value means, as the table words it. Empty for an entry the
    /// table words only through its qualifiers.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The table's further columns for this entry, when it has them: a
    /// grouping (0 02 004's "Evaporation" and "Evapotranspiration"), a second
    /// part of the meaning (0 11 037's peak beside its average), or a note.
    pub fn qualifiers(&self) -> &'static [&'static str] {
        self.qualifiers
    }
}

/// Shorthand for the generated code and flag table rows.
#[cfg(feature = "code-tables")]
const fn c(figure: Figure, name: &'static str, qualifiers: &'static [&'static str]) -> CodeEntry {
    CodeEntry {
        figure,
        name,
        qualifiers,
    }
}

/// One element's code or flag table.
#[cfg(feature = "code-tables")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CodeTable {
    descriptor: Descriptor,
    entries: &'static [CodeEntry],
}

#[cfg(feature = "code-tables")]
impl CodeTable {
    /// The element the table is for.
    pub fn descriptor(&self) -> Descriptor {
        self.descriptor
    }

    /// Every entry, in table order, headings included.
    pub fn entries(&self) -> &'static [CodeEntry] {
        self.entries
    }

    /// Every code table entry whose figures include `code`, in table order.
    ///
    /// Usually one or none. More than one when the table gives a code
    /// different meanings under different headings, as 0 20 105 does
    /// depending on 0 20 104. A flag table has no code figures, so this
    /// finds nothing in one.
    pub fn for_code(&self, code: u32) -> impl Iterator<Item = &'static CodeEntry> + use<> {
        self.entries.iter().filter(move |entry| {
            matches!(entry.figure, Figure::Code { first, last, .. } if (first..=last).contains(&code))
        })
    }
}

/// The code or flag table for the Table B element `descriptor`, at the latest
/// master table version.
///
/// `None` for an element that isn't a code or flag table, and for one whose
/// table the WMO publishes elsewhere rather than in BUFR's own code tables:
/// the originating centers (0 01 033, Common Code Table C-1), the satellites
/// (0 01 007), and the like.
#[cfg(feature = "code-tables")]
pub fn code_table(descriptor: Descriptor) -> Option<CodeTable> {
    let all = tables_code_flag::CODE_TABLES;
    all.binary_search_by_key(&descriptor.fxxyyy(), |(d, _)| *d)
        .ok()
        .map(|i| CodeTable {
            descriptor,
            entries: all[i].1,
        })
}

#[cfg(all(test, feature = "wmo-tables"))]
mod tests {
    use super::*;

    /// Every older definition's range, from both files.
    fn ranges() -> Vec<(u8, u8)> {
        let elements = [tables_eccodes::OLDER_ELEMENTS, tables_wmo::OLDER_ELEMENTS];
        let sequences = [tables_eccodes::OLDER_SEQUENCES, tables_wmo::OLDER_SEQUENCES];
        let mut out: Vec<(u8, u8)> = elements
            .iter()
            .flat_map(|o| o.iter().map(|(f, l, _)| (*f, *l)))
            .collect();
        out.extend(
            sequences
                .iter()
                .flat_map(|o| o.iter().map(|(f, l, _, _)| (*f, *l))),
        );
        out
    }

    /// The version used and the generated ranges agree: a range holds every
    /// version that reads as one of the versions inside it, and no other, so
    /// a lookup for a named version and for the version used answer alike.
    #[test]
    fn every_range_holds_whole_runs_of_the_version_used() {
        let ranges = ranges();
        assert!(ranges.len() > 100, "only {} ranges", ranges.len());
        for named in 0..=u8::MAX {
            let used = master_table_version_used(named);
            assert!(
                master_table_versions().contains(&used),
                "v{named} reads as v{used}"
            );
            for &(first, last) in &ranges {
                assert_eq!(
                    (first..=last).contains(&named),
                    (first..=last).contains(&used),
                    "v{named} reads as v{used}, and the range {first} to {last} holds one of them"
                );
            }
        }
    }

    /// An exact `YYY` row answers before a row written `YYY` for the same
    /// `XX`, whichever comes first in the list.
    #[test]
    fn an_exact_operator_row_comes_before_a_yyy_row() {
        let rows = [
            op(5, None, "any"),
            op(5, Some(7), "seven"),
            op(6, Some(1), "six one"),
        ];
        let name = |n| find_operator(&rows, d(n)).map(|o| o.name);
        assert_eq!(name(205_007), Some("seven"));
        assert_eq!(name(205_008), Some("any"));
        assert_eq!(name(206_001), Some("six one"));
        assert_eq!(name(206_002), None);
    }
}
