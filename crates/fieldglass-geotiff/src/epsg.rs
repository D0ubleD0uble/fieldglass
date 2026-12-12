//! The EPSG codes the GeoKeys name, looked up in the table generated from
//! the EPSG dataset (`epsg_table.rs`, `tools/gen_epsg_table.py`), and an
//! EPSG conversion turned into the projection parameters core places.
//!
//! The table is a subset of the dataset (owner decision 3 on #1975): the
//! CRSs common in weather and climate rasters, every ellipsoid, prime
//! meridian and unit a user-defined CRS may name by code, and the UTM zones
//! of WGS 84, NAD83 and ETRS89, which are computed here rather than listed.
//! A code outside it is not guessed at: the CRS is refused, naming the code.

use fieldglass_core::projection::{CrsParams, Earth};

use crate::epsg_table;

/// A geographic 2D CRS.
#[derive(Debug)]
pub(crate) struct GeographicCrs {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) datum: u16,
    pub(crate) angular_unit: u16,
    /// Deprecated in the dataset. Kept for the files older writers made,
    /// and said in the CRS's label.
    pub(crate) deprecated: bool,
}

/// A projected CRS: a geographic base and a conversion.
#[derive(Debug)]
pub(crate) struct ProjectedCrs {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) base: u16,
    pub(crate) conversion: u16,
    pub(crate) linear_unit: u16,
    /// Deprecated in the dataset. Kept for the files older writers made,
    /// and said in the CRS's label.
    pub(crate) deprecated: bool,
}

/// A map projection by method and parameters. Angles are degrees, lengths
/// metres, scales unity.
#[derive(Debug)]
pub(crate) struct Conversion {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) method: u16,
    pub(crate) method_name: &'static str,
    pub(crate) params: &'static [(u16, f64)],
}

/// A geodetic datum: its ellipsoid and prime meridian.
#[derive(Debug)]
pub(crate) struct Datum {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) ellipsoid: u16,
    pub(crate) prime_meridian: u16,
}

/// The second defining parameter of an ellipsoid, as the dataset gives it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Figure {
    InverseFlattening(f64),
    SemiMinor(f64),
}

/// An ellipsoid of the Earth.
#[derive(Debug)]
pub(crate) struct Ellipsoid {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) semi_major_m: f64,
    pub(crate) figure: Figure,
}

impl Ellipsoid {
    pub(crate) fn earth(&self) -> Earth {
        match self.figure {
            Figure::InverseFlattening(rf) => Earth::from_inverse_flattening(self.semi_major_m, rf),
            Figure::SemiMinor(b) => Earth::ellipsoid(self.semi_major_m, b),
        }
    }
}

/// A prime meridian, `longitude` degrees east of Greenwich.
#[derive(Debug)]
pub(crate) struct PrimeMeridian {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) longitude: f64,
}

/// Whether a unit measures lengths or angles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitKind {
    Length,
    Angle,
}

/// A unit: one of it is `size` metres or degrees.
#[derive(Debug)]
pub(crate) struct Unit {
    pub(crate) code: u16,
    pub(crate) name: &'static str,
    pub(crate) kind: UnitKind,
    pub(crate) size: f64,
}

/// The EPSG code of the Greenwich meridian.
pub(crate) const GREENWICH: u16 = 8901;

/// Every slice of the table is sorted by code, which its tests hold it to.
macro_rules! by_code {
    ($fn:ident, $table:ident, $ty:ty) => {
        pub(crate) fn $fn(code: u16) -> Option<&'static $ty> {
            epsg_table::$table
                .binary_search_by_key(&code, |row| row.code)
                .ok()
                .map(|i| &epsg_table::$table[i])
        }
    };
}

by_code!(geographic_crs, GEOGRAPHIC_CRS, GeographicCrs);
by_code!(projected_crs_row, PROJECTED_CRS, ProjectedCrs);
by_code!(conversion_row, CONVERSIONS, Conversion);
by_code!(datum, DATUMS, Datum);
by_code!(ellipsoid, ELLIPSOIDS, Ellipsoid);
by_code!(prime_meridian, PRIME_MERIDIANS, PrimeMeridian);
by_code!(unit, UNITS, Unit);

/// One UTM family the reader computes: CRS codes from `first`, zone numbers
/// in `zones`, on the geographic CRS `base`.
struct UtmFamily {
    first: u16,
    zones: std::ops::RangeInclusive<u16>,
    base: u16,
    north: bool,
}

/// The four families `tools/gen_epsg_table.py` checks the formula against,
/// zone by zone, in the dataset.
const UTM: [UtmFamily; 4] = [
    UtmFamily {
        first: 32601,
        zones: 1..=60,
        base: 4326,
        north: true,
    },
    UtmFamily {
        first: 32701,
        zones: 1..=60,
        base: 4326,
        north: false,
    },
    UtmFamily {
        first: 26901,
        zones: 1..=23,
        base: 4269,
        north: true,
    },
    UtmFamily {
        first: 25828,
        zones: 28..=37,
        base: 4258,
        north: true,
    },
];

/// A projected CRS as the reader uses it: a row of the table, or a UTM zone
/// computed by formula.
#[derive(Debug, Clone)]
pub(crate) struct Projected {
    pub(crate) name: String,
    pub(crate) base: u16,
    pub(crate) conversion: ConversionRef,
    pub(crate) linear_unit: u16,
}

/// A conversion, from the table or a UTM zone.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ConversionRef {
    Table(&'static Conversion),
    Utm { zone: u16, north: bool },
}

/// The projected CRS with this code, or `None` when the table holds none.
pub(crate) fn projected_crs(code: u16) -> Option<Projected> {
    for family in &UTM {
        let zone = code
            .checked_sub(family.first)
            .map(|z| z + family.zones.start());
        if let Some(zone) = zone.filter(|z| family.zones.contains(z)) {
            let base = geographic_crs(family.base)?;
            return Some(Projected {
                name: format!(
                    "{} / UTM zone {zone}{}",
                    base.name,
                    if family.north { 'N' } else { 'S' }
                ),
                base: family.base,
                conversion: ConversionRef::Utm {
                    zone,
                    north: family.north,
                },
                linear_unit: METRE,
            });
        }
    }
    let row = projected_crs_row(code)?;
    Some(Projected {
        name: row.name.to_owned(),
        base: row.base,
        conversion: ConversionRef::Table(conversion_row(row.conversion)?),
        linear_unit: row.linear_unit,
    })
}

/// The conversion with this code, as a GeoTIFF's `ProjectionGeoKey` names
/// it: a UTM zone's (16001 to 16060 north, 16101 to 16160 south) or one in
/// the table.
pub(crate) fn conversion(code: u16) -> Option<ConversionRef> {
    match code {
        16001..=16060 => Some(ConversionRef::Utm {
            zone: code - 16000,
            north: true,
        }),
        16101..=16160 => Some(ConversionRef::Utm {
            zone: code - 16100,
            north: false,
        }),
        _ => conversion_row(code).map(ConversionRef::Table),
    }
}

/// The metre's EPSG code.
pub(crate) const METRE: u16 = 9001;

impl ConversionRef {
    /// The conversion's name, as a refusal names it.
    pub(crate) fn name(&self) -> String {
        match self {
            Self::Table(c) => c.name.to_owned(),
            Self::Utm { zone, north } => {
                format!("UTM zone {zone}{}", if *north { 'N' } else { 'S' })
            }
        }
    }

    /// The projection parameters on `earth`, with the false easting and
    /// northing stated in a model unit of `unit_m` metres.
    pub(crate) fn params(&self, earth: Earth, unit_m: f64) -> CrsParams {
        match *self {
            Self::Utm { zone, north } => {
                CrsParams::transverse_mercator(earth, 0.0, 6.0 * f64::from(zone) - 183.0, 0.9996)
                    .with_false_origin(
                        500_000.0 / unit_m,
                        if north { 0.0 } else { 10_000_000.0 / unit_m },
                    )
            }
            Self::Table(c) => method_params(c, earth, unit_m),
        }
    }
}

/// One parameter of a conversion. The generator holds every conversion of a
/// method read here to exactly the parameters its arm takes, so a missing
/// one is a table that was edited by hand.
fn param(c: &Conversion, code: u16) -> f64 {
    c.params
        .iter()
        .find(|(p, _)| *p == code)
        .map(|&(_, v)| v)
        .unwrap_or_else(|| panic!("EPSG conversion {} lacks parameter {code}", c.code))
}

/// An EPSG conversion as [`CrsParams`]. A method core has no constructor
/// for is [`CrsParams::other`], named, which the placement refuses as an
/// unknown method; so is a spherical method stated on an ellipsoid, and a
/// Mercator whose latitude of origin is not the equator.
fn method_params(c: &Conversion, earth: Earth, unit_m: f64) -> CrsParams {
    let p = |code| param(c, code);
    let false_origin =
        |crs: CrsParams, e: u16, n: u16| crs.with_false_origin(p(e) / unit_m, p(n) / unit_m);
    match c.method {
        // Transverse Mercator.
        9807 => false_origin(
            CrsParams::transverse_mercator(earth, p(8801), p(8802), p(8805)),
            8806,
            8807,
        ),
        // Lambert azimuthal equal-area; the spherical form only on a sphere,
        // where the two are the same formulas.
        9820 => false_origin(
            CrsParams::lambert_azimuthal_equal_area(earth, p(8801), p(8802)),
            8806,
            8807,
        ),
        1027 if earth.is_sphere() => false_origin(
            CrsParams::lambert_azimuthal_equal_area(earth, p(8801), p(8802)),
            8806,
            8807,
        ),
        // Popular Visualisation Pseudo-Mercator: the spherical formulas on
        // the ellipsoid's semi-major axis (EPSG method 1024), as core's
        // Mercator documents for EPSG:3857.
        1024 if p(8801) == 0.0 => false_origin(
            CrsParams::mercator(Earth::sphere(earth.semi_major_m()), p(8802), 0.0),
            8806,
            8807,
        ),
        // Mercator, variants A and B.
        9804 if p(8801) == 0.0 => false_origin(
            CrsParams::mercator_with_scale(earth, p(8802), p(8805)),
            8806,
            8807,
        ),
        9805 => false_origin(CrsParams::mercator(earth, p(8802), p(8823)), 8806, 8807),
        // Lambert conformal conic, one and two parallels.
        9801 => false_origin(
            CrsParams::lambert_conformal_conic_with_scale(earth, p(8801), p(8802), p(8805)),
            8806,
            8807,
        ),
        9802 => false_origin(
            CrsParams::lambert_conformal_conic(earth, (p(8823), p(8824)), p(8821), p(8822)),
            8826,
            8827,
        ),
        // Polar stereographic, variants A and B. Variant B's pole is the
        // one in the standard parallel's hemisphere (EPSG Guidance Note 7-2).
        9810 => false_origin(
            CrsParams::polar_stereographic_with_scale(earth, p(8801), p(8802), p(8805)),
            8806,
            8807,
        ),
        9829 if p(8832) != 0.0 => false_origin(
            CrsParams::polar_stereographic(earth, 90.0_f64.copysign(p(8832)), p(8833), p(8832)),
            8806,
            8807,
        ),
        _ => CrsParams::other(c.method_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted<T>(rows: &[T], code: impl Fn(&T) -> u16) -> bool {
        rows.windows(2).all(|w| code(&w[0]) < code(&w[1]))
    }

    #[test]
    fn every_table_is_sorted_by_code_with_no_repeats() {
        assert!(sorted(epsg_table::GEOGRAPHIC_CRS, |r| r.code));
        assert!(sorted(epsg_table::PROJECTED_CRS, |r| r.code));
        assert!(sorted(epsg_table::CONVERSIONS, |r| r.code));
        assert!(sorted(epsg_table::DATUMS, |r| r.code));
        assert!(sorted(epsg_table::ELLIPSOIDS, |r| r.code));
        assert!(sorted(epsg_table::PRIME_MERIDIANS, |r| r.code));
        assert!(sorted(epsg_table::UNITS, |r| r.code));
    }

    /// Every code one row names in another resolves, so a lookup that
    /// starts in the table never ends in a missing row.
    #[test]
    fn every_reference_in_the_table_resolves() {
        for g in epsg_table::GEOGRAPHIC_CRS {
            let d = datum(g.datum).unwrap_or_else(|| panic!("{}", g.code));
            assert!(ellipsoid(d.ellipsoid).is_some(), "{}", d.code);
            assert!(prime_meridian(d.prime_meridian).is_some(), "{}", d.code);
            assert_eq!(unit(g.angular_unit).unwrap().kind, UnitKind::Angle);
        }
        for p in epsg_table::PROJECTED_CRS {
            assert!(geographic_crs(p.base).is_some(), "{}", p.code);
            assert!(conversion_row(p.conversion).is_some(), "{}", p.code);
            assert_eq!(unit(p.linear_unit).unwrap().kind, UnitKind::Length);
        }
        for family in &UTM {
            assert!(geographic_crs(family.base).is_some());
        }
    }

    /// Every conversion in the table reads: a method with an arm finds all
    /// its parameters (a missing one would panic), and any other is named.
    #[test]
    fn every_conversion_in_the_table_reads() {
        for c in epsg_table::CONVERSIONS {
            let crs = ConversionRef::Table(c).params(Earth::WGS84, 1.0);
            let sphere = ConversionRef::Table(c).params(Earth::sphere(6_371_000.0), 1.0);
            assert!(!crs.method_name().is_empty() && !sphere.method_name().is_empty());
        }
    }

    #[test]
    fn a_utm_zone_is_computed_from_its_code() {
        let p = projected_crs(32633).unwrap();
        assert_eq!(p.name, "WGS 84 / UTM zone 33N");
        assert_eq!(p.base, 4326);
        let p = projected_crs(32760).unwrap();
        assert_eq!(p.name, "WGS 84 / UTM zone 60S");
        let p = projected_crs(26915).unwrap();
        assert_eq!(p.name, "NAD83 / UTM zone 15N");
        assert_eq!(p.base, 4269);
        let p = projected_crs(25832).unwrap();
        assert_eq!(p.name, "ETRS89 / UTM zone 32N");
        // Past each family's last zone, and the deprecated ETRS89 zone 38.
        for code in [32661, 32700, 32761, 26924, 25838, 25827] {
            let p = projected_crs(code);
            assert!(
                p.as_ref().is_none_or(|p| !p.name.contains("UTM zone")),
                "{code}: {p:?}"
            );
        }
    }

    #[test]
    fn a_units_size_is_in_metres_or_degrees() {
        assert_eq!(unit(9001).unwrap().size, 1.0);
        assert_eq!(unit(9102).unwrap().size, 1.0);
        assert!((unit(9003).unwrap().size - 1200.0 / 3937.0).abs() < 1e-15);
        assert!((unit(9105).unwrap().size - 0.9).abs() < 1e-15);
        assert_eq!(unit(9002).unwrap().size, 0.3048);
        // Sexagesimal DMS is no scale, so it is not a unit here.
        assert!(unit(9110).is_none());
    }
}
