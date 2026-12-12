//! How a decoder refuses a WMO code-table value it does not decode.
//!
//! A one-octet GRIB2 code table splits its 256 values into the entries it
//! defines, reserved ranges, often a range reserved for local use (192 to
//! 254), and 255 for missing. A decoder that meets a value outside the
//! entries it reads says which of those it is, because the two error kinds
//! mean different things to a caller (#1061):
//!
//! - **Reserved**: the edition of the table this build knows (WMO GRIB2
//!   tables version 35) gives the value no meaning, so the section is read
//!   as damaged. [`FieldglassError::Parse`]. A later edition can assign a
//!   reserved value, and then its entry moves to the caller's own match.
//! - **Local use**: valid GRIB2 whose meaning a center defines, which this
//!   build does not read. [`FieldglassError::UnsupportedSection`].
//! - **Missing (255)**: the section does not state the value. Every caller
//!   here needs it to decode, so the section cannot be decoded.
//!   [`FieldglassError::Parse`].
//!
//! An entry the table defines and the decoder does not read (IEEE 128-bit,
//! say) is the caller's own [`FieldglassError::UnsupportedSection`], worded
//! for what it is.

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

impl CodeTable {
    /// The refusal of `value`, which `context` (the template or packing
    /// reading it) met and the table does not define: damage when it is
    /// reserved or missing, not read here when it is for local use.
    ///
    /// `field` overrides the table's own name for the field, for a template
    /// whose key is spelled differently (`unpackedSubsetPrecision`).
    pub(crate) fn refuse(&self, context: &str, field: Option<&str>, value: u8) -> FieldglassError {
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
            _ => FieldglassError::Parse(format!(
                "{context}: {field} {value} is reserved in Code Table {number}, which \
                 defines {}, so the section is damaged",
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
        let t = &SPATIAL_DIFFERENCING_ORDER;
        assert!(parse(t.refuse("x", None, 0)));
        assert!(parse(t.refuse("x", None, 191)));
        assert!(matches!(
            t.refuse("x", None, 192),
            FieldglassError::UnsupportedSection(_)
        ));
        assert!(matches!(
            t.refuse("x", None, 254),
            FieldglassError::UnsupportedSection(_)
        ));
        assert!(parse(t.refuse("x", None, 255)));
        // A table with no local-use range reserves 192 to 254 too.
        assert!(parse(PRECISION.refuse("x", None, 192)));
        assert!(parse(PRECISION.refuse("x", None, 254)));
    }
}
