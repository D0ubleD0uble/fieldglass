//! How a decoder refuses a WMO code-table value it does not decode.
//!
//! A one-octet GRIB2 code table splits its 256 values into the entries it
//! defines, reserved ranges, often a range reserved for local use (192 to
//! 254), and 255 for missing. A decoder that meets a value outside the
//! entries it reads says which of those it is, because the two error kinds
//! mean different things to a caller (#1061):
//!
//! - **Reserved**: the edition of the table this build knows (WMO GRIB2
//!   tables version 35) gives the value no meaning. In a message that follows
//!   that edition or an earlier one the section is read as damaged:
//!   [`FieldglassError::Parse`]. A message whose §1 states a newer master
//!   tables version (36 to 254) may use a value that edition assigned, so
//!   there the same value is a valid file this build does not read:
//!   [`FieldglassError::UnsupportedSection`]. See [`Tables`].
//! - **Local use**: valid GRIB2 whose meaning a center defines, which this
//!   build does not read. [`FieldglassError::UnsupportedSection`].
//! - **Missing (255)**: the section does not state the value. Every caller
//!   here needs it to decode, so the section cannot be decoded.
//!   [`FieldglassError::Parse`], whatever the tables version.
//!
//! An entry the table defines and the decoder does not read (IEEE 128-bit,
//! say) is the caller's own [`FieldglassError::UnsupportedSection`], worded
//! for what it is.
//!
//! Template numbers (Code Tables 3.1, 4.0 and 5.0) are not refused here. A
//! template this build does not model is
//! [`FieldglassError::UnsupportedSection`] whether the table defines its
//! number or reserves it, since a later edition can define a reserved one.

use fieldglass_core::FieldglassError;

/// A WMO code table, as a refusal names it.
pub(crate) struct CodeTable {
    /// The table's number, `"5.6"`.
    pub number: &'static str,
    /// The field it codes, as a refusal names it.
    pub field: &'static str,
    /// The entries the table defines, in words.
    pub defines: &'static str,
    /// Whether the table reserves 192 to 254 for local use.
    pub local_use: bool,
}

/// Code Table 5.4, group splitting method.
pub(crate) const GROUP_SPLITTING: CodeTable = CodeTable {
    number: "5.4",
    field: "group splitting method",
    defines: "0, row by row, and 1, general",
    local_use: true,
};

/// Code Table 5.5, missing value management for complex packing.
pub(crate) const MISSING_VALUE_MANAGEMENT: CodeTable = CodeTable {
    number: "5.5",
    field: "missing-value management",
    defines: "0, none; 1, primary; and 2, primary and secondary",
    local_use: true,
};

/// Code Table 5.6, order of spatial differencing.
pub(crate) const SPATIAL_DIFFERENCING_ORDER: CodeTable = CodeTable {
    number: "5.6",
    field: "spatial-differencing order",
    defines: "1, first order, and 2, second order",
    local_use: true,
};

/// Code Table 5.7, precision of floating-point numbers.
pub(crate) const PRECISION: CodeTable = CodeTable {
    number: "5.7",
    field: "precision",
    defines: "1, IEEE 32-bit; 2, IEEE 64-bit; and 3, IEEE 128-bit",
    local_use: false,
};

/// Code Table 3.25, type of bi-Fourier truncation (§3).
pub(crate) const BIFOURIER_TRUNCATION: CodeTable = CodeTable {
    number: "3.25",
    field: "bi-Fourier truncation type",
    defines: "77, rectangular; 88, elliptic; and 99, diamond",
    local_use: true,
};

/// Code Table 5.25, type of bi-Fourier sub-truncation (§5).
pub(crate) const BIFOURIER_SUB_TRUNCATION: CodeTable = CodeTable {
    number: "5.25",
    field: "bi-Fourier sub-truncation type",
    defines: "77, rectangular; 88, elliptic; and 99, diamond",
    local_use: false,
};

/// The edition of the WMO GRIB2 master tables a message follows: §1 octet 10
/// (Code Table 1.0), which decides what a reserved value means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tables {
    master_version: u8,
}

impl Tables {
    /// The newest master tables version whose reserved ranges this build
    /// knows.
    pub(crate) const KNOWN_VERSION: u8 = 35;

    /// A message that follows the edition this build knows.
    pub(crate) const KNOWN: Self = Self {
        master_version: Self::KNOWN_VERSION,
    };

    /// The tables a message whose §1 states `master_version` follows.
    pub(crate) const fn of(master_version: u8) -> Self {
        Self { master_version }
    }

    /// Whether the message follows an edition newer than the one this build
    /// knows. 255 is "missing" in Code Table 1.0 and names no edition, so it
    /// is not newer: the known edition's reserved ranges apply.
    pub(crate) const fn newer_than_known(self) -> bool {
        self.master_version > Self::KNOWN_VERSION && self.master_version != 255
    }

    /// The refusal of a value the known edition reserves. `statement` says
    /// what the section states and which table reserves it ("ordering 7 is
    /// reserved in Code Table 3.12"); this adds the consequence. In the known
    /// edition or an earlier one the section is damaged
    /// ([`FieldglassError::Parse`]). In a newer one the value may be defined,
    /// so it is not read here ([`FieldglassError::UnsupportedSection`]).
    pub(crate) fn reserved(self, statement: &str) -> FieldglassError {
        let known = Self::KNOWN_VERSION;
        if self.newer_than_known() {
            FieldglassError::UnsupportedSection(format!(
                "{statement} as of version {known} of the GRIB2 tables, and this message \
                 follows version {}, which may define it; Fieldglass does not read it",
                self.master_version
            ))
        } else {
            FieldglassError::Parse(format!("{statement}, so the section is damaged"))
        }
    }
}

impl CodeTable {
    /// The refusal of `value`, which `context` (the template or packing
    /// reading it) met and the table does not define: damage when it is
    /// missing, or reserved in `tables` (see [`Tables::reserved`]), and not
    /// read here when it is for local use.
    ///
    /// `field` overrides the table's own name for the field, for a template
    /// whose key is spelled differently (`unpackedSubsetPrecision`).
    pub(crate) fn refuse(
        &self,
        context: &str,
        field: Option<&str>,
        value: u8,
        tables: Tables,
    ) -> FieldglassError {
        let field = field.unwrap_or(self.field);
        let number = self.number;
        match value {
            255 => FieldglassError::Parse(format!(
                "{context}: {field} is coded missing (255 in Code Table {number}), and \
                 the section cannot be decoded without it"
            )),
            192..=254 if self.local_use => FieldglassError::UnsupportedSection(format!(
                "{context}: {field} {value} is in the range Code Table {number} reserves \
                 for local use, whose meaning a center defines and Fieldglass does not read"
            )),
            _ => tables.reserved(&format!(
                "{context}: {field} {value} is reserved in Code Table {number}, which \
                 defines {}",
                self.defines
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_range_gets_its_kind() {
        let parse = |e: FieldglassError| matches!(e, FieldglassError::Parse(_));
        let unread = |e: FieldglassError| matches!(e, FieldglassError::UnsupportedSection(_));
        let t = &SPATIAL_DIFFERENCING_ORDER;
        let known = Tables::KNOWN;
        assert!(parse(t.refuse("x", None, 0, known)));
        assert!(parse(t.refuse("x", None, 191, known)));
        assert!(unread(t.refuse("x", None, 192, known)));
        assert!(unread(t.refuse("x", None, 254, known)));
        assert!(parse(t.refuse("x", None, 255, known)));
        // A table with no local-use range reserves 192 to 254 too.
        assert!(parse(PRECISION.refuse("x", None, 192, known)));
        assert!(parse(PRECISION.refuse("x", None, 254, known)));
    }

    /// A reserved value is damage up to the known edition and not read here
    /// after it; local use and missing do not depend on the edition.
    #[test]
    fn a_newer_edition_makes_a_reserved_value_unread() {
        let parse = |e: FieldglassError| matches!(e, FieldglassError::Parse(_));
        let unread = |e: FieldglassError| matches!(e, FieldglassError::UnsupportedSection(_));
        let t = &SPATIAL_DIFFERENCING_ORDER;
        for (version, newer) in [
            (0, false),
            (5, false),
            (35, false),
            (255, false),
            (36, true),
            (254, true),
        ] {
            let tables = Tables::of(version);
            assert_eq!(tables.newer_than_known(), newer, "version {version}");
            assert_eq!(
                unread(t.refuse("x", None, 3, tables)),
                newer,
                "version {version}"
            );
            assert!(
                unread(t.refuse("x", None, 200, tables)),
                "version {version}"
            );
            assert!(parse(t.refuse("x", None, 255, tables)), "version {version}");
        }
        let FieldglassError::UnsupportedSection(text) = t.refuse("x", None, 3, Tables::of(36))
        else {
            panic!("a newer edition's reserved value is not read here");
        };
        assert!(
            text.contains("version 35") && text.contains("version 36"),
            "{text}"
        );
    }
}
