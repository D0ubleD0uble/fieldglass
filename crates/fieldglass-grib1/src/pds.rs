use fieldglass_core::FieldglassError;

use crate::tables::{CENTRE_ECMWF, CENTRE_NCEP};

/// Section 1, the Product Definition Section — what the field is, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductDefinition {
    /// Length of the section in bytes, from its own 3-octet length prefix.
    pub section_len: u32,
    /// Parameter table version. Values from 128 select a center-local table.
    pub table_version: u8,
    /// Originating center code (WMO Common Code Table C-1), which together
    /// with `table_version` selects the parameter table.
    pub originating_centre: u8,
    /// Generating process / model id, defined by the originating center.
    pub generating_process: u8,
    /// Predefined grid number (ON388 Table B). Only meaningful when `has_gds`
    /// is false, where it is the message's only grid definition.
    pub grid_number: u8,
    /// True if a Grid Description Section follows.
    pub has_gds: bool,
    /// True if a Bit Map Section follows.
    pub has_bms: bool,
    /// Parameter id, resolved against Table 2 for `table_version`.
    pub parameter_id: u8,
    /// Level (fixed surface) type, ON388 Table 3.
    pub level_type: u8,
    /// First level value byte (interpretation depends on level_type).
    pub level_value_1: u8,
    /// Second level value byte (interpretation depends on level_type).
    pub level_value_2: u8,
    /// Year within the century (1–100).
    pub reference_year: u8,
    /// Reference month, 1–12.
    pub reference_month: u8,
    /// Reference day of the month, 1–31.
    pub reference_day: u8,
    /// Reference hour, 0–23 UTC.
    pub reference_hour: u8,
    /// Reference minute, 0–59.
    pub reference_minute: u8,
    /// Time unit indicator (WMO Table 4).
    pub time_unit: u8,
    /// P1: forecast period / start of time range.
    pub p1: u8,
    /// P2: end of time range (used with time_range).
    pub p2: u8,
    /// Time range indicator (WMO Table 5).
    pub time_range: u8,
    /// Century (e.g. 21 for the 2000s).
    pub century: u8,
    /// Sub-center code, meaningful only paired with `originating_centre`.
    pub sub_centre: u8,
    /// Decimal scale factor (signed).
    pub decimal_scale_factor: i16,
}

/// Parse the Product Definition Section starting at `bytes[0]`.
/// `bytes` should begin immediately after the Indicator Section (offset 8 in the message).
pub fn parse_product_definition(bytes: &[u8]) -> Result<ProductDefinition, FieldglassError> {
    if bytes.len() < 28 {
        return Err(FieldglassError::Parse(format!(
            "PDS requires at least 28 bytes, got {}",
            bytes.len()
        )));
    }
    let section_len = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
    if section_len < 28 {
        return Err(FieldglassError::Parse(format!(
            "PDS section_len {section_len} is below minimum of 28"
        )));
    }
    if bytes.len() < section_len as usize {
        return Err(FieldglassError::Parse(format!(
            "PDS section_len {section_len} exceeds available bytes {}",
            bytes.len()
        )));
    }

    let flag = bytes[7];
    let has_gds = flag & 0x80 != 0;
    let has_bms = flag & 0x40 != 0;

    // PDS decimal scale factor D is sign-magnitude per WMO (octet 27 high
    // bit is sign, low 15 bits are magnitude) — NOT two's-complement.
    // Reading it as plain i16 turns small negatives like -2 (wire 0x8002)
    // into -32766, which silently scales every decoded value to infinity.
    let decimal_scale_factor =
        fieldglass_core::bits::sign_magnitude_i16(u16::from_be_bytes([bytes[26], bytes[27]]));

    Ok(ProductDefinition {
        section_len,
        table_version: bytes[3],
        originating_centre: bytes[4],
        generating_process: bytes[5],
        grid_number: bytes[6],
        has_gds,
        has_bms,
        parameter_id: bytes[8],
        level_type: bytes[9],
        level_value_1: bytes[10],
        level_value_2: bytes[11],
        reference_year: bytes[12],
        reference_month: bytes[13],
        reference_day: bytes[14],
        reference_hour: bytes[15],
        reference_minute: bytes[16],
        time_unit: bytes[17],
        p1: bytes[18],
        p2: bytes[19],
        time_range: bytes[20],
        century: bytes[24],
        sub_centre: bytes[25],
        decimal_scale_factor,
    })
}

/// MARS types that are a whole ensemble's product rather than one member:
/// `em` (17, ensemble mean) and `es` (18, ensemble standard deviation).
const MARS_TYPE_EM: u8 = 17;
const MARS_TYPE_ES: u8 = 18;

/// The ensemble member a message names in its center's PDS extension, or
/// `None` where it names none that this reads (#1793). `pds` is the parsed
/// section and `octets` the section's bytes from its first octet, at least
/// `pds.section_len` long.
///
/// FM 92 GRIB1 has no octet for the member, so it is read from the two
/// extensions that carry one:
///
/// - ECMWF's local definitions 1 and 36 (MARS labelling or ensemble forecast
///   data, and the same for the long-window 4D-Var system), which ECMWF uses
///   for centre 98 and for any center whose sub-center is 98. Octet 41 is the
///   definition, 43 the MARS type, 50 the perturbation number (eccodes
///   `number`) and 51 the number of forecasts in the ensemble. It is a member
///   where eccodes maps the message to template 4.1 or 4.11: an ensemble of a
///   stated size (octet 51 not 0) whose type is neither the mean (`em`) nor
///   the standard deviation (`es`). A control forecast is member 0.
/// - NCEP's ensemble extension (ON388 Appendix C), for centre 7, when octet 41
///   (the application) is 1, an ensemble. Octet 42 is the type and 43 the
///   identification number. A control (type 1) is member 0, high or low
///   resolution, and a negatively or positively perturbed forecast (types 2
///   and 3) is its identification number, as NCEP's own GRIB1 to GRIB2
///   converter writes template 4.1's perturbation number. A cluster (4) or the
///   whole ensemble (5) is no member.
///
/// An NCEP pair's negative and positive perturbation (`n1` and `p1`) have one
/// number, as they do in GRIB2, where the type of ensemble forecast tells them
/// apart.
pub(crate) fn ensemble_member(pds: &ProductDefinition, octets: &[u8]) -> Option<u8> {
    // Only the section's own octets, never what follows it.
    let section = octets.get(..usize::try_from(pds.section_len).ok()?)?;
    // PDS octet n is `section[n - 1]`.
    let octet = |n: usize| section.get(n - 1).copied();
    if pds.originating_centre == CENTRE_ECMWF || pds.sub_centre == CENTRE_ECMWF {
        if !matches!(octet(41)?, 1 | 36) {
            return None;
        }
        let mars_type = octet(43)?;
        let (number, ensemble_size) = (octet(50)?, octet(51)?);
        let derived = matches!(mars_type, MARS_TYPE_EM | MARS_TYPE_ES);
        (ensemble_size != 0 && !derived).then_some(number)
    } else if pds.originating_centre == CENTRE_NCEP {
        if octet(41)? != 1 {
            return None;
        }
        match octet(42)? {
            1 => Some(0),
            2 | 3 => octet(43),
            _ => None,
        }
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimum-valid 28-byte PDS with the trailing two octets (the
    /// decimal scale factor D) set to `d_bytes`.
    fn pds_with_d(d_bytes: [u8; 2]) -> [u8; 28] {
        let mut bytes = [0u8; 28];
        bytes[0..3].copy_from_slice(&[0, 0, 28]);
        bytes[26] = d_bytes[0];
        bytes[27] = d_bytes[1];
        bytes
    }

    #[test]
    fn decimal_scale_factor_negative_uses_sign_magnitude() {
        // 0x8002 = sign bit set, magnitude 2 → D = -2.
        // Two's-complement decode would give -32766 and silently scale every
        // decoded value by 10^32766 → +inf. Regression test for the bug
        // surfaced by comparing real ECMWF files against eccodes.
        let bytes = pds_with_d([0x80, 0x02]);
        let pds = parse_product_definition(&bytes).expect("PDS parses");
        assert_eq!(pds.decimal_scale_factor, -2);
    }

    #[test]
    fn decimal_scale_factor_positive() {
        let bytes = pds_with_d([0x00, 0x03]);
        let pds = parse_product_definition(&bytes).expect("PDS parses");
        assert_eq!(pds.decimal_scale_factor, 3);
    }

    #[test]
    fn decimal_scale_factor_zero() {
        let bytes = pds_with_d([0x00, 0x00]);
        let pds = parse_product_definition(&bytes).expect("PDS parses");
        assert_eq!(pds.decimal_scale_factor, 0);
    }

    /// A PDS of `len` octets from `centre` and `sub_centre`, with the octets
    /// from 41 set to `extension`, even past the section's end, where the
    /// next section's bytes would be; the rest 0.
    fn extended(centre: u8, sub_centre: u8, len: u8, extension: &[(usize, u8)]) -> Vec<u8> {
        let mut bytes = vec![0u8; usize::from(len).max(51) + 16];
        bytes[0..3].copy_from_slice(&[0, 0, len]);
        bytes[4] = centre;
        bytes[25] = sub_centre;
        for &(octet, value) in extension {
            bytes[octet - 1] = value;
        }
        bytes
    }

    fn member(bytes: &[u8]) -> Option<u8> {
        let pds = parse_product_definition(bytes).expect("PDS parses");
        ensemble_member(&pds, bytes)
    }

    /// ECMWF local definition 1: definition, MARS type (pf = 11), number,
    /// ensemble size.
    fn ecmwf_member(definition: u8, mars_type: u8, number: u8, size: u8) -> [(usize, u8); 4] {
        [(41, definition), (43, mars_type), (50, number), (51, size)]
    }

    #[test]
    fn an_ecmwf_member_is_octet_50_of_an_ensemble() {
        let pf = ecmwf_member(1, 11, 7, 50);
        assert_eq!(member(&extended(98, 0, 52, &pf)), Some(7));
        assert_eq!(
            member(&extended(98, 0, 56, &ecmwf_member(36, 11, 3, 25))),
            Some(3)
        );
        // Another center using ECMWF's definitions by its sub-center.
        assert_eq!(member(&extended(80, 98, 52, &pf)), Some(7));
        assert_eq!(member(&extended(7, 98, 52, &pf)), Some(7));
        // The control.
        assert_eq!(
            member(&extended(98, 0, 52, &ecmwf_member(1, 10, 0, 50))),
            Some(0)
        );
    }

    #[test]
    fn an_ecmwf_message_that_is_no_member_has_none() {
        // No ensemble size, the mean (17) and the spread (18).
        for ext in [
            ecmwf_member(1, 11, 7, 0),
            ecmwf_member(1, 17, 0, 50),
            ecmwf_member(1, 18, 0, 50),
            // Another local definition: 5, forecast probability, numbers its
            // probabilities in octet 50.
            ecmwf_member(5, 11, 7, 50),
        ] {
            assert_eq!(member(&extended(98, 0, 52, &ext)), None, "{ext:?}");
        }
        // Rome, with its own sub-center, writes no ECMWF definition.
        assert_eq!(
            member(&extended(80, 0, 52, &ecmwf_member(1, 11, 7, 50))),
            None
        );
    }

    #[test]
    fn a_member_past_the_section_is_not_read() {
        // A 45-octet section ends before octets 50 and 51, which are then
        // the next section's bytes: they are not read.
        assert_eq!(
            member(&extended(98, 0, 45, &ecmwf_member(1, 11, 7, 50))),
            None
        );
        assert_eq!(
            member(&extended(98, 0, 50, &ecmwf_member(1, 11, 7, 50))),
            None
        );
        assert_eq!(
            member(&extended(98, 0, 51, &ecmwf_member(1, 11, 7, 50))),
            Some(7)
        );
        // NCEP's type is octet 42, its identification number 43.
        let p5 = [(41, 1), (42, 3), (43, 5)];
        assert_eq!(member(&extended(7, 2, 41, &p5)), None);
        assert_eq!(member(&extended(7, 2, 42, &p5)), None);
        assert_eq!(member(&extended(7, 2, 43, &p5)), Some(5));
        assert_eq!(
            member(&extended(98, 0, 28, &ecmwf_member(1, 11, 7, 50))),
            None
        );
        assert_eq!(member(&extended(7, 2, 28, &p5)), None);
    }

    #[test]
    fn an_ncep_member_is_read_from_its_type() {
        let ncep = |kind: u8, id: u8| member(&extended(7, 2, 45, &[(41, 1), (42, kind), (43, id)]));
        assert_eq!(ncep(1, 1), Some(0), "high-resolution control");
        assert_eq!(ncep(1, 2), Some(0), "low-resolution control");
        assert_eq!(ncep(2, 1), Some(1), "n1");
        assert_eq!(ncep(3, 1), Some(1), "p1");
        assert_eq!(ncep(3, 20), Some(20));
        assert_eq!(ncep(4, 1), None, "a cluster");
        assert_eq!(ncep(5, 0), None, "the whole ensemble");
        assert_eq!(ncep(0, 3), None, "no type ON388 defines");
        // Octet 41 is not 1, an ensemble.
        let other = extended(7, 2, 45, &[(41, 2), (42, 3), (43, 5)]);
        assert_eq!(member(&other), None);
        // Another center with NCEP's octets.
        let ukmo = extended(74, 2, 45, &[(41, 1), (42, 3), (43, 5)]);
        assert_eq!(member(&ukmo), None);
    }
}
