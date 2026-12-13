//! A grid stated as a coordinate reference system and an affine transform,
//! turned into a [`GridGeometry`].
//!
//! GRIB states a grid's family and its numbers in one template. A GeoTIFF and
//! a CF `grid_mapping` say the same thing in two parts instead: a CRS by its
//! projection method and parameters, and where the raster's pixels sit in that
//! CRS's plane. [`raster_geometry`] is the one place the two parts become one
//! of the [`GridGeometry`] variants the GRIB readers already build, so the
//! GeoTIFF reader and CF placement cannot place the same grid two ways.
//!
//! [`CrsParams`] is the first part, with a constructor per projection method.
//! [`RasterTransform`] is the second: a tie point and pixel scale, a GeoTIFF
//! `ModelTransformation`, or the cell centers of CF coordinate axes.
//!
//! # What is placed
//!
//! - Geographic, as [`GridGeometry::LatLon`].
//! - Mercator on a sphere, Web Mercator (EPSG:3857) among them, as
//!   [`GridGeometry::Mercator`].
//! - Transverse Mercator, UTM among them, on a sphere or an ellipsoid, as
//!   [`GridGeometry::TransverseMercator`].
//! - Lambert azimuthal equal-area, on a sphere or an ellipsoid, as
//!   [`GridGeometry::LambertAzimuthal`].
//! - Lambert conformal conic and polar stereographic on a sphere, as
//!   [`GridGeometry::Lambert`] and [`GridGeometry::PolarStereo`].
//!
//! Anything else is refused with a [`CrsRefusal`] that says why, rather than
//! placed approximately: those two conics on an ellipsoid (their projectors
//! are spherical, and a sphere would put a continental grid kilometres off),
//! a transform that rotates or shears the raster, and a method this module
//! does not know.
//!
//! # Raster space
//!
//! A [`GridGeometry`] places cell centers. Per GeoTIFF 1.1 (OGC 19-008r4,
//! Annex B.2.2), a PixelIsArea raster's integer raster coordinates are the
//! corners of its pixels, so `(0, 0)` is the top-left corner of the first
//! pixel and its center is at `(0.5, 0.5)`. A PixelIsPoint raster's integer
//! raster coordinates are its pixels themselves, so `(0, 0)` is the first
//! pixel's center. [`RasterType`] says which, and the half-pixel offset is
//! applied here.
//!
//! The model space axes are easting then northing, or longitude then
//! latitude, in GeoTIFF 1.0 and 1.1 alike, whatever axis order the CRS's own
//! definition gives (OGC 19-008r4 section 7.3: "fixed at (lon,lat,height) ...
//! regardless of the model space CRS definition"). So EPSG:4326, whose EPSG
//! axis order is latitude first, is still read with `x` as the longitude.
//!
//! Row `j` of the result is row `j` of the raster as stored. A raster stored
//! north-up steps south between rows and one stored south-up steps north,
//! which the planar families carry as the sign of `dy` and the lat/lon and
//! Mercator families as the order of their corner latitudes.

use super::{
    DEG2RAD, GridGeometry, LambertAzimuthalParams, LambertAzimuthalProjector, LambertParams,
    LambertProjector, LatLonParams, MercatorParams, PolarStereoParams, PolarStereoProjector,
    RAD2DEG, TransverseMercatorParams, is_oblate_spheroid,
};
use crate::error::quoted;

/// The figure of the Earth a CRS is defined on: a sphere, or an oblate
/// ellipsoid of revolution.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Earth {
    semi_major_m: f64,
    semi_minor_m: f64,
}

impl Earth {
    /// The WGS 84 ellipsoid: semi-major axis 6 378 137 m, inverse flattening
    /// 298.257 223 563.
    pub const WGS84: Self = Self {
        semi_major_m: 6_378_137.0,
        semi_minor_m: 6_378_137.0 * (1.0 - 1.0 / 298.257_223_563),
    };

    /// A sphere of `radius_m` metres.
    #[must_use]
    pub fn sphere(radius_m: f64) -> Self {
        Self {
            semi_major_m: radius_m,
            semi_minor_m: radius_m,
        }
    }

    /// An ellipsoid with these semi-axes, in metres.
    #[must_use]
    pub fn ellipsoid(semi_major_m: f64, semi_minor_m: f64) -> Self {
        Self {
            semi_major_m,
            semi_minor_m,
        }
    }

    /// An ellipsoid by its semi-major axis and inverse flattening. An inverse
    /// flattening of zero is a sphere, as GeoTIFF and CF both write one.
    #[must_use]
    pub fn from_inverse_flattening(semi_major_m: f64, inverse_flattening: f64) -> Self {
        if inverse_flattening == 0.0 {
            return Self::sphere(semi_major_m);
        }
        Self::ellipsoid(
            semi_major_m,
            semi_major_m * (1.0 - 1.0 / inverse_flattening),
        )
    }

    /// The semi-major axis, in metres.
    #[must_use]
    pub fn semi_major_m(&self) -> f64 {
        self.semi_major_m
    }

    /// The semi-minor axis, in metres.
    #[must_use]
    pub fn semi_minor_m(&self) -> f64 {
        self.semi_minor_m
    }

    /// Whether the two axes are equal, to a part in 10¹²: closer than that,
    /// no grid on Earth could tell the figure from a sphere.
    #[must_use]
    pub fn is_sphere(&self) -> bool {
        (self.semi_major_m - self.semi_minor_m).abs() <= self.semi_major_m.abs() * 1e-12
    }

    /// Whether the axes describe a body at all: both finite and positive, and
    /// oblate or a sphere ([`is_oblate_spheroid`]).
    fn is_body(&self) -> bool {
        is_oblate_spheroid(self.semi_major_m, self.semi_minor_m)
    }
}

/// How a projection method is stated. Private, so a method can gain a
/// parameter without breaking a caller; the constructors on [`CrsParams`]
/// are the public surface.
#[derive(Debug, Clone, PartialEq)]
enum Method {
    Geographic,
    /// `k0` is the scale on the equator, `cos(φ_ts)` for a standard parallel.
    Mercator {
        central_meridian: f64,
        k0: f64,
        /// The parallel `k0` was taken from, for variant B; kept so a
        /// parallel past a pole, or on one, can be refused.
        standard_parallel: Option<f64>,
    },
    TransverseMercator {
        latitude_of_origin: f64,
        central_meridian: f64,
        k0: f64,
    },
    LambertAzimuthal {
        latitude_of_center: f64,
        longitude_of_center: f64,
    },
    LambertConic {
        standard_parallels: (f64, f64),
        latitude_of_origin: f64,
        central_meridian: f64,
        /// The scale on the standard parallel of a one-parallel cone stated by
        /// its scale factor, or 1.
        k0: f64,
    },
    PolarStereo {
        latitude_of_origin: f64,
        central_meridian: f64,
        true_scale: TrueScale,
    },
    Other(String),
}

/// Where a polar stereographic projection is true to scale.
#[derive(Debug, Clone, Copy, PartialEq)]
enum TrueScale {
    /// Along this parallel (EPSG method 9829, variant B).
    Parallel(f64),
    /// At the pole, scaled by this factor (EPSG method 9810, variant A).
    PoleScale(f64),
}

/// A coordinate reference system by its projection method and parameters:
/// the first half of what [`raster_geometry`] places.
///
/// Angles are degrees. The false easting and northing, like the raster's
/// model coordinates, are in the CRS's model unit, which is the metre unless
/// [`with_model_unit`](Self::with_model_unit) says otherwise. Each constructor
/// takes the parameters its method needs and no others, so nothing is
/// defaulted silently.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CrsParams {
    method: Method,
    earth: Earth,
    false_easting: f64,
    false_northing: f64,
    model_unit: f64,
}

impl CrsParams {
    fn new(method: Method, earth: Earth) -> Self {
        Self {
            method,
            earth,
            false_easting: 0.0,
            false_northing: 0.0,
            model_unit: 1.0,
        }
    }

    /// A geographic CRS: model `x` is the longitude and `y` the latitude, in
    /// degrees unless [`with_model_unit`](Self::with_model_unit) says
    /// otherwise. The Earth is recorded but changes no position.
    #[must_use]
    pub fn geographic(earth: Earth) -> Self {
        Self::new(Method::Geographic, earth)
    }

    /// Mercator, true to scale along `standard_parallel` (EPSG method 9805,
    /// variant B; `0` is the equator). Placed on a sphere only.
    ///
    /// Web Mercator (EPSG:3857, method 1024) is this on
    /// `Earth::sphere(6_378_137.0)` with both angles zero: its formulas are the
    /// spherical ones on the WGS 84 semi-major axis, and the latitudes they
    /// give are WGS 84 latitudes.
    #[must_use]
    pub fn mercator(earth: Earth, central_meridian: f64, standard_parallel: f64) -> Self {
        let standard_parallel = snap_pole(standard_parallel);
        let k0 = (standard_parallel * DEG2RAD).cos();
        Self::new(
            Method::Mercator {
                central_meridian,
                k0,
                standard_parallel: Some(standard_parallel),
            },
            earth,
        )
    }

    /// Mercator with a scale factor on the equator (EPSG method 9804,
    /// variant A). Placed on a sphere only.
    #[must_use]
    pub fn mercator_with_scale(earth: Earth, central_meridian: f64, scale_factor: f64) -> Self {
        Self::new(
            Method::Mercator {
                central_meridian,
                k0: scale_factor,
                standard_parallel: None,
            },
            earth,
        )
    }

    /// Transverse Mercator (EPSG method 9807); a UTM zone is one with
    /// `latitude_of_origin` 0, `scale_factor` 0.9996 and a false easting of
    /// 500 000 m.
    #[must_use]
    pub fn transverse_mercator(
        earth: Earth,
        latitude_of_origin: f64,
        central_meridian: f64,
        scale_factor: f64,
    ) -> Self {
        let latitude_of_origin = snap_pole(latitude_of_origin);
        Self::new(
            Method::TransverseMercator {
                latitude_of_origin,
                central_meridian,
                k0: scale_factor,
            },
            earth,
        )
    }

    /// Lambert azimuthal equal-area (EPSG method 9820), centered on
    /// `(latitude_of_center, longitude_of_center)`.
    #[must_use]
    pub fn lambert_azimuthal_equal_area(
        earth: Earth,
        latitude_of_center: f64,
        longitude_of_center: f64,
    ) -> Self {
        let latitude_of_center = snap_pole(latitude_of_center);
        Self::new(
            Method::LambertAzimuthal {
                latitude_of_center,
                longitude_of_center,
            },
            earth,
        )
    }

    /// Lambert conformal conic with two standard parallels (EPSG method 9802),
    /// or one, tangent, when the two are equal. The false origin is at
    /// `(latitude_of_origin, central_meridian)`. Placed on a sphere only, until
    /// #1982.
    #[must_use]
    pub fn lambert_conformal_conic(
        earth: Earth,
        standard_parallels: (f64, f64),
        latitude_of_origin: f64,
        central_meridian: f64,
    ) -> Self {
        let standard_parallels = (
            snap_pole(standard_parallels.0),
            snap_pole(standard_parallels.1),
        );
        let latitude_of_origin = snap_pole(latitude_of_origin);
        Self::new(
            Method::LambertConic {
                standard_parallels,
                latitude_of_origin,
                central_meridian,
                k0: 1.0,
            },
            earth,
        )
    }

    /// Lambert conformal conic with one standard parallel, the latitude of
    /// origin, scaled there by `scale_factor` (EPSG method 9801). Placed on a
    /// sphere with a scale factor of 1 only.
    #[must_use]
    pub fn lambert_conformal_conic_with_scale(
        earth: Earth,
        latitude_of_origin: f64,
        central_meridian: f64,
        scale_factor: f64,
    ) -> Self {
        let latitude_of_origin = snap_pole(latitude_of_origin);
        Self::new(
            Method::LambertConic {
                standard_parallels: (latitude_of_origin, latitude_of_origin),
                latitude_of_origin,
                central_meridian,
                k0: scale_factor,
            },
            earth,
        )
    }

    /// Polar stereographic, true to scale along `standard_parallel` (EPSG
    /// method 9829, variant B). `latitude_of_origin` is the pole, 90 or -90,
    /// and `central_meridian` the meridian straight down from it. Placed on a
    /// sphere only, until #1982.
    ///
    /// [`raster_geometry`] also refuses, as
    /// [`UnsupportedForm`](CrsRefusalKind::UnsupportedForm), a
    /// `latitude_of_origin` other than ±90 and a `standard_parallel` in the
    /// other hemisphere from the pole; and, as
    /// [`Invalid`](CrsRefusalKind::Invalid), either latitude past a pole. A
    /// `standard_parallel` of 0, true scale on the equator, is valid for
    /// either pole, and the pole is `latitude_of_origin`'s.
    #[must_use]
    pub fn polar_stereographic(
        earth: Earth,
        latitude_of_origin: f64,
        central_meridian: f64,
        standard_parallel: f64,
    ) -> Self {
        let (latitude_of_origin, standard_parallel) =
            (snap_pole(latitude_of_origin), snap_pole(standard_parallel));
        Self::new(
            Method::PolarStereo {
                latitude_of_origin,
                central_meridian,
                true_scale: TrueScale::Parallel(standard_parallel),
            },
            earth,
        )
    }

    /// Polar stereographic scaled by `scale_factor` at the pole (EPSG method
    /// 9810, variant A). Placed on a sphere only, until #1982.
    ///
    /// [`raster_geometry`] also refuses, as
    /// [`UnsupportedForm`](CrsRefusalKind::UnsupportedForm), a
    /// `latitude_of_origin` other than ±90 and a `scale_factor` outside 0.5
    /// to 1: the scale at the pole is `(1 + sin|φ|) / 2` for the parallel `φ`
    /// it is true along, so below 0.5 (k0 < 0.5) no parallel gives it. A
    /// `latitude_of_origin` past a pole is
    /// [`Invalid`](CrsRefusalKind::Invalid).
    #[must_use]
    pub fn polar_stereographic_with_scale(
        earth: Earth,
        latitude_of_origin: f64,
        central_meridian: f64,
        scale_factor: f64,
    ) -> Self {
        let latitude_of_origin = snap_pole(latitude_of_origin);
        Self::new(
            Method::PolarStereo {
                latitude_of_origin,
                central_meridian,
                true_scale: TrueScale::PoleScale(scale_factor),
            },
            earth,
        )
    }

    /// A method this module does not place, by the name the file gives it.
    /// [`raster_geometry`] refuses it as [`CrsRefusalKind::UnknownMethod`],
    /// naming it, so a reader need not word that refusal itself.
    #[must_use]
    pub fn other(method: impl Into<String>) -> Self {
        Self::new(Method::Other(method.into()), Earth::WGS84)
    }

    /// These parameters with a false easting and northing, in the model unit.
    #[must_use]
    pub fn with_false_origin(mut self, false_easting: f64, false_northing: f64) -> Self {
        self.false_easting = false_easting;
        self.false_northing = false_northing;
        self
    }

    /// These parameters with a model unit other than the metre (for a
    /// projected CRS) or the degree (for a geographic one): `size` is one
    /// unit in metres or degrees, such as 0.3048 for the international foot
    /// or 1000 for CF coordinates in kilometres. The raster's model
    /// coordinates and the false easting and northing are all in it.
    #[must_use]
    pub fn with_model_unit(mut self, size: f64) -> Self {
        self.model_unit = size;
        self
    }

    /// The method's name, as a refusal names it.
    #[must_use]
    pub fn method_name(&self) -> &str {
        match &self.method {
            Method::Geographic => "geographic",
            Method::Mercator { .. } => "Mercator",
            Method::TransverseMercator { .. } => "transverse Mercator",
            Method::LambertAzimuthal { .. } => "Lambert azimuthal equal-area",
            Method::LambertConic { .. } => "Lambert conformal conic",
            Method::PolarStereo { .. } => "polar stereographic",
            Method::Other(name) => name,
        }
    }

    /// The Earth the CRS is defined on.
    #[must_use]
    pub fn earth(&self) -> Earth {
        self.earth
    }
}

/// Where a raster's integer raster coordinates fall on its pixels: GeoTIFF's
/// `GTRasterTypeGeoKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RasterType {
    /// `(0, 0)` is the top-left corner of the first pixel, and its center is
    /// at `(0.5, 0.5)` (GeoTIFF's default, `RasterPixelIsArea` = 1).
    PixelIsArea,
    /// `(0, 0)` is the center of the first pixel (`RasterPixelIsPoint` = 2).
    PixelIsPoint,
}

/// Where a raster's pixels sit in its CRS's model space: the second half of
/// what [`raster_geometry`] places.
///
/// Model `x` is `c[0] + c[1]·I + c[2]·J` and model `y` is
/// `c[3] + c[4]·I + c[5]·J`, for raster column `I` and row `J`, in the order
/// GDAL calls a geotransform. Which point of a pixel `(I, J)` names is the
/// [`RasterType`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct RasterTransform {
    coefficients: [f64; 6],
    raster_type: RasterType,
    /// Whether a `ModelTransformation` had a projective last row, which no
    /// affine transform can carry.
    projective: bool,
}

impl RasterTransform {
    /// From the six coefficients above.
    #[must_use]
    pub fn from_coefficients(coefficients: [f64; 6], raster_type: RasterType) -> Self {
        Self {
            coefficients,
            raster_type,
            projective: false,
        }
    }

    /// From one GeoTIFF tie point and the pixel scale (`ModelTiepointTag` and
    /// `ModelPixelScaleTag`): raster point `raster` is at model point
    /// `model`, and a pixel is `scale.0` model units across and `scale.1`
    /// down. Per GeoTIFF 1.1 Annex B.6, model `y` *decreases* as the row
    /// grows by a positive `scale.1`; a negative one is a south-up raster.
    #[must_use]
    pub fn from_tie_point(
        raster: (f64, f64),
        model: (f64, f64),
        scale: (f64, f64),
        raster_type: RasterType,
    ) -> Self {
        let (i, j) = raster;
        let (x, y) = model;
        let (sx, sy) = scale;
        Self::from_coefficients([x - i * sx, sx, 0.0, y + j * sy, 0.0, -sy], raster_type)
    }

    /// From a GeoTIFF `ModelTransformationTag`: sixteen values, a 4 x 4 matrix
    /// row by row, taking `(I, J, K, 1)` to `(X, Y, Z, 1)`. The `K` and `Z`
    /// terms play no part in a 2-D raster. A last row other than
    /// `(0, 0, 0, 1)` is projective, and [`raster_geometry`] refuses it.
    #[must_use]
    pub fn from_model_transformation(matrix: &[f64; 16], raster_type: RasterType) -> Self {
        let m = matrix;
        Self {
            coefficients: [m[3], m[0], m[1], m[7], m[4], m[5]],
            raster_type,
            projective: m[12] != 0.0 || m[13] != 0.0 || m[14] != 0.0 || m[15] != 1.0,
        }
    }

    /// From the cell centers of two evenly spaced coordinate axes, as a CF
    /// file states them: column `i` is at `x0 + i·dx` and row `j` at
    /// `y0 + j·dy`.
    #[must_use]
    pub fn from_cell_centers(x0: f64, dx: f64, y0: f64, dy: f64) -> Self {
        Self::from_coefficients([x0, dx, 0.0, y0, 0.0, dy], RasterType::PixelIsPoint)
    }

    /// The six coefficients, in the order [`from_coefficients`](Self::from_coefficients) takes them.
    #[must_use]
    pub fn coefficients(&self) -> [f64; 6] {
        self.coefficients
    }

    /// Where the integer raster coordinates fall on a pixel.
    #[must_use]
    pub fn raster_type(&self) -> RasterType {
        self.raster_type
    }

    /// The model coordinates of the center of pixel `(i, j)`.
    fn pixel_center(&self, i: f64, j: f64) -> (f64, f64) {
        let half = match self.raster_type {
            RasterType::PixelIsArea => 0.5,
            RasterType::PixelIsPoint => 0.0,
        };
        let [x0, xi, xj, y0, yi, yj] = self.coefficients;
        let (i, j) = (i + half, j + half);
        (x0 + xi * i + xj * j, y0 + yi * i + yj * j)
    }
}

/// Which kind of thing [`raster_geometry`] refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CrsRefusalKind {
    /// A method placed only on a sphere, stated on an ellipsoid: Mercator,
    /// Lambert conformal conic and polar stereographic (#1982).
    Ellipsoidal,
    /// A transform that rotates, shears or is projective, which no grid
    /// family here carries.
    RotatedTransform,
    /// A projection method this module does not place.
    UnknownMethod,
    /// A placed method in a form this module does not carry, such as an
    /// oblique stereographic or a lat/lon raster stored east to west.
    UnsupportedForm,
    /// Numbers that describe no grid: not finite, a zero pixel size, an Earth
    /// that is no body, a latitude past a pole, or a corner the projection
    /// cannot reach.
    Invalid,
}

/// Why [`raster_geometry`] placed nothing. Its [`Display`](std::fmt::Display)
/// is worded for a person and may change; match on
/// [`kind`](Self::kind) instead.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CrsRefusal {
    kind: CrsRefusalKind,
    reason: String,
}

impl CrsRefusal {
    fn new(kind: CrsRefusalKind, reason: impl Into<String>) -> Self {
        Self {
            kind,
            reason: reason.into(),
        }
    }

    /// What kind of refusal this is.
    #[must_use]
    pub fn kind(&self) -> CrsRefusalKind {
        self.kind
    }

    /// Why, worded for a person.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl std::fmt::Display for CrsRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for CrsRefusal {}

/// How far a rotation or shear term may be from zero, relative to the pixel
/// size, and still be rounding in a writer rather than a rotation: over a
/// raster 100 000 pixels across it moves the last pixel 10⁻⁴ of a pixel.
const ROTATION_TOLERANCE: f64 = 1e-9;

/// How far past a pole a geographic pixel center may sit and still be the
/// pole, in degrees: rounding in a writer, not a position. A projection
/// parameter latitude this close to ±90 is the pole too ([`snap_pole`]).
const POLE_TOLERANCE_DEG: f64 = 1e-9;

/// A parameter latitude within [`POLE_TOLERANCE_DEG`] of a pole, as the
/// pole. A latitude converted from another unit misses ±90 by rounding: π/2
/// radians is 90.00000000000001 degrees, and 100 grads 89.99999999999999.
/// Every constructor that takes a latitude snaps it, so the checks and the
/// projector see the pole the file meant.
fn snap_pole(lat: f64) -> f64 {
    if (lat.abs() - 90.0).abs() <= POLE_TOLERANCE_DEG {
        90.0_f64.copysign(lat)
    } else {
        lat
    }
}

/// The [`GridGeometry`] of a `width` x `height` raster laid on `crs` by
/// `transform`, or why there is none.
///
/// The grid's point `(i, j)` is the center of the raster's pixel in column
/// `i` and row `j` as stored, wherever the raster's corner is and whichever
/// way it runs: see [the module](self) for raster space and axis order.
///
/// # Errors
///
/// A [`CrsRefusal`], whose [`kind`](CrsRefusal::kind) says which of these it
/// is:
///
/// - [`Ellipsoidal`](CrsRefusalKind::Ellipsoidal): Mercator, Lambert
///   conformal conic or polar stereographic on an ellipsoid.
/// - [`RotatedTransform`](CrsRefusalKind::RotatedTransform): a transform with
///   a rotation or shear term, or a projective one.
/// - [`UnknownMethod`](CrsRefusalKind::UnknownMethod): [`CrsParams::other`].
/// - [`UnsupportedForm`](CrsRefusalKind::UnsupportedForm): a polar
///   stereographic projection not centered on a pole, scaled at the pole by
///   more than 1 or by less than 0.5 (no parallel gives such a scale), or
///   true to scale along a parallel in the other hemisphere from its pole; a
///   one-parallel Lambert cone scaled by other than 1; a geographic or
///   Mercator raster whose columns run east to west, or that reaches more
///   than once around the globe.
/// - [`Invalid`](CrsRefusalKind::Invalid): a raster with no pixels, numbers
///   that are not finite, a zero pixel size, an Earth that is no body, a
///   parameter latitude past a pole (or that is not a number), a Mercator
///   standard parallel on a pole (a parameter latitude within 1e-9 degrees
///   of a pole is the pole, so a unit conversion's rounding is neither), a pixel center past a pole, or a raster
///   the projection places no corner of. These are checked before the
///   other kinds, so a CRS that is both damaged and of a form not placed is
///   reported as `Invalid`.
pub fn raster_geometry(
    crs: &CrsParams,
    transform: &RasterTransform,
    width: u32,
    height: u32,
) -> Result<GridGeometry, CrsRefusal> {
    use CrsRefusalKind::{Invalid, RotatedTransform};

    check_crs(crs)?;
    if width == 0 || height == 0 {
        return Err(CrsRefusal::new(
            Invalid,
            format!("a raster of {width} x {height} pixels has no cell to place"),
        ));
    }
    let [_, xi, xj, _, yi, yj] = transform.coefficients;
    if !transform.coefficients.iter().all(|c| c.is_finite())
        || !crs.false_easting.is_finite()
        || !crs.false_northing.is_finite()
        || !(crs.model_unit.is_finite() && crs.model_unit > 0.0)
    {
        return Err(CrsRefusal::new(
            Invalid,
            "the transform or the CRS states a number that is not finite, or a model unit that \
             is not positive",
        ));
    }
    if transform.projective {
        return Err(CrsRefusal::new(
            RotatedTransform,
            "the raster's ModelTransformation is projective, not affine",
        ));
    }
    if xi == 0.0 || yj == 0.0 {
        return Err(CrsRefusal::new(
            Invalid,
            "a pixel of the raster is zero model units across or down",
        ));
    }
    if xj.abs() > xi.abs() * ROTATION_TOLERANCE || yi.abs() > yj.abs() * ROTATION_TOLERANCE {
        return Err(CrsRefusal::new(
            RotatedTransform,
            "the raster is rotated or sheared against its CRS, which no grid here carries",
        ));
    }

    let unit = crs.model_unit;
    let (x0, y0) = transform.pixel_center(0.0, 0.0);
    let (x0, y0) = (x0 * unit, y0 * unit);
    let (dx, dy) = (xi * unit, yj * unit);
    let (fe, fn_) = (crs.false_easting * unit, crs.false_northing * unit);
    let (ni, nj) = (width, height);
    let last = |first: f64, step: f64, n: u32| first + f64::from(n - 1) * step;

    let geometry = match crs.method {
        Method::Geographic => {
            let (lon_first, lat_first) = (x0, y0);
            let (lon_last, lat_last) = (last(x0, dx, ni), last(y0, dy, nj));
            check_columns(dx, lon_first, lon_last)?;
            GridGeometry::LatLon(LatLonParams {
                ni,
                nj,
                lat_first: latitude(lat_first)?,
                lon_first,
                lat_last: latitude(lat_last)?,
                lon_last,
            })
        }
        Method::Mercator {
            central_meridian,
            k0,
            ..
        } => {
            let r = crs.earth.semi_major_m * k0;
            let lon = |x: f64| central_meridian + (x - fe) / r * RAD2DEG;
            let lat = |y: f64| ((y - fn_) / r).sinh().atan() * RAD2DEG;
            let (lon_first, lon_last) = (lon(x0), lon(last(x0, dx, ni)));
            check_columns(dx, lon_first, lon_last)?;
            GridGeometry::Mercator(MercatorParams {
                ni,
                nj,
                lat_first: lat(y0),
                lon_first,
                lat_last: lat(last(y0, dy, nj)),
                lon_last,
            })
        }
        Method::TransverseMercator {
            latitude_of_origin,
            central_meridian,
            k0,
        } => GridGeometry::TransverseMercator(TransverseMercatorParams {
            semi_major_m: crs.earth.semi_major_m,
            semi_minor_m: crs.earth.semi_minor_m,
            ni,
            nj,
            lat_ref: latitude_of_origin,
            lon_ref: central_meridian,
            scale_factor: k0,
            false_easting_m: fe,
            false_northing_m: fn_,
            x1_metres: x0,
            y1_metres: y0,
            dx_metres: dx,
            dy_metres: dy,
        }),
        Method::LambertAzimuthal {
            latitude_of_center,
            longitude_of_center,
        } => {
            let params = LambertAzimuthalParams {
                semi_major_m: crs.earth.semi_major_m,
                semi_minor_m: crs.earth.semi_minor_m,
                ni,
                nj,
                lat_first: latitude_of_center,
                lon_first: longitude_of_center,
                standard_parallel: latitude_of_center,
                central_longitude: longitude_of_center,
                dx_metres: dx,
                dy_metres: dy,
            };
            let (lat_first, lon_first) =
                LambertAzimuthalProjector::new(params).inverse_xy(x0 - fe, y0 - fn_);
            GridGeometry::LambertAzimuthal(LambertAzimuthalParams {
                lat_first,
                lon_first,
                ..params
            })
        }
        Method::LambertConic {
            standard_parallels: (latin1, latin2),
            latitude_of_origin,
            central_meridian,
            ..
        } => {
            let params = LambertParams {
                earth_radius_m: crs.earth.semi_major_m,
                ni,
                nj,
                lat_first: latitude_of_origin,
                lon_first: central_meridian,
                // The cone's `ρ₀` is taken at `lad`, so the plane's origin is
                // the false origin the false easting and northing measure from.
                lad: latitude_of_origin,
                lov: central_meridian,
                dx_metres: dx,
                dy_metres: dy,
                latin1,
                latin2,
            };
            let (lat_first, lon_first) =
                LambertProjector::new(params).inverse_xy(x0 - fe, y0 - fn_);
            GridGeometry::Lambert(LambertParams {
                lat_first,
                lon_first,
                ..params
            })
        }
        Method::PolarStereo {
            latitude_of_origin,
            central_meridian,
            true_scale,
        } => {
            let (south_pole, lad) = polar_form(latitude_of_origin, true_scale)?;
            let params = PolarStereoParams {
                earth_radius_m: crs.earth.semi_major_m,
                ni,
                nj,
                lat_first: latitude_of_origin,
                lon_first: central_meridian,
                lov: central_meridian,
                lad,
                dx_metres: dx,
                dy_metres: dy,
                south_pole,
            };
            let (lat_first, lon_first) =
                PolarStereoProjector::new(params).inverse_xy(x0 - fe, y0 - fn_);
            GridGeometry::PolarStereo(PolarStereoParams {
                lat_first,
                lon_first,
                ..params
            })
        }
        Method::Other(_) => unreachable!("refused above"),
    };

    // The four corners have to be places: a grid whose projection has no
    // usable constants, or whose corner is off the projection's disc, is no
    // grid, and the projectors answer `None` for it.
    let corners = [(0, 0), (ni - 1, 0), (0, nj - 1), (ni - 1, nj - 1)];
    if corners.iter().all(|&(i, j)| {
        geometry
            .forward(i, j)
            .is_some_and(|(a, b)| a.is_finite() && b.is_finite())
    }) {
        Ok(geometry)
    } else {
        Err(CrsRefusal::new(
            Invalid,
            format!(
                "the {} parameters place no point at a corner of this raster",
                crs.method_name()
            ),
        ))
    }
}

/// The refusals that depend on the CRS alone, before any raster is laid on
/// it: an unknown method, an Earth that is no body, a method placed on a
/// sphere only, and a form of a method no grid here carries. A caller that
/// has to read data to build the transform asks this first, so a CRS that
/// will be refused anyway costs no read.
pub(crate) fn check_crs(crs: &CrsParams) -> Result<(), CrsRefusal> {
    use CrsRefusalKind::{Ellipsoidal, Invalid, UnknownMethod, UnsupportedForm};

    if let Method::Other(name) = &crs.method {
        return Err(CrsRefusal::new(
            UnknownMethod,
            format!(
                "the projection method {name} is not one Fieldglass places",
                name = quoted(name)
            ),
        ));
    }
    check_parameter_latitudes(&crs.method)?;
    let needs_sphere = matches!(
        crs.method,
        Method::Mercator { .. } | Method::LambertConic { .. } | Method::PolarStereo { .. }
    );
    if !matches!(crs.method, Method::Geographic) {
        if !crs.earth.is_body() {
            return Err(CrsRefusal::new(
                Invalid,
                format!(
                    "the Earth's semi-axes, {} m and {} m, describe no body",
                    crs.earth.semi_major_m, crs.earth.semi_minor_m
                ),
            ));
        }
        if needs_sphere && !crs.earth.is_sphere() {
            return Err(CrsRefusal::new(
                Ellipsoidal,
                format!(
                    "{} is placed on a sphere only, and this CRS is on an ellipsoid",
                    crs.method_name()
                ),
            ));
        }
    }
    match crs.method {
        Method::Mercator { k0, .. } => {
            if !(k0.is_finite() && k0 > 0.0) {
                return Err(CrsRefusal::new(
                    Invalid,
                    format!("a Mercator scale factor of {k0} is no scale"),
                ));
            }
        }
        Method::LambertConic { k0, .. } => {
            if k0 != 1.0 {
                return Err(CrsRefusal::new(
                    UnsupportedForm,
                    format!(
                        "a one-parallel Lambert cone scaled by {k0} on its parallel is not \
                         placed; only a scale factor of 1 is"
                    ),
                ));
            }
        }
        Method::PolarStereo {
            latitude_of_origin,
            true_scale,
            ..
        } => {
            polar_form(latitude_of_origin, true_scale)?;
        }
        _ => {}
    }
    Ok(())
}

/// Every latitude a method states as a parameter has to be on the globe:
/// within 90 degrees of the equator, and a number. One past a pole is no
/// place, so the CRS is [`Invalid`](CrsRefusalKind::Invalid), checked before
/// any refusal of a valid form so a damaged number is reported as damage. A
/// Mercator parallel on a pole is refused the same way: the cylinder's scale
/// there, `cos φ`, is zero.
fn check_parameter_latitudes(method: &Method) -> Result<(), CrsRefusal> {
    let past_pole = |what: &str, lat: f64| -> Result<(), CrsRefusal> {
        if lat.abs() <= 90.0 {
            Ok(())
        } else if !lat.is_finite() {
            Err(CrsRefusal::new(
                CrsRefusalKind::Invalid,
                format!("a {what} of {lat} is not a latitude"),
            ))
        } else {
            Err(CrsRefusal::new(
                CrsRefusalKind::Invalid,
                format!("a {what} of {lat} degrees is past the pole"),
            ))
        }
    };
    match *method {
        Method::Geographic | Method::Other(_) => {}
        Method::Mercator {
            standard_parallel, ..
        } => {
            if let Some(lat) = standard_parallel {
                past_pole("Mercator standard parallel", lat)?;
                if lat.abs() == 90.0 {
                    return Err(CrsRefusal::new(
                        CrsRefusalKind::Invalid,
                        format!(
                            "a Mercator standard parallel of {lat} degrees is on the pole, \
                             where the projection has no scale"
                        ),
                    ));
                }
            }
        }
        Method::TransverseMercator {
            latitude_of_origin, ..
        } => past_pole("latitude of origin", latitude_of_origin)?,
        Method::LambertAzimuthal {
            latitude_of_center, ..
        } => past_pole("latitude of center", latitude_of_center)?,
        Method::LambertConic {
            standard_parallels: (one, two),
            latitude_of_origin,
            ..
        } => {
            past_pole("standard parallel", one)?;
            past_pole("standard parallel", two)?;
            past_pole("latitude of origin", latitude_of_origin)?;
        }
        Method::PolarStereo {
            latitude_of_origin,
            true_scale,
            ..
        } => {
            past_pole("latitude of origin", latitude_of_origin)?;
            if let TrueScale::Parallel(lat) = true_scale {
                past_pole("standard parallel", lat)?;
            }
        }
    }
    Ok(())
}

/// A polar stereographic CRS as the projector takes it: which pole, and the
/// latitude of true scale.
fn polar_form(latitude_of_origin: f64, true_scale: TrueScale) -> Result<(bool, f64), CrsRefusal> {
    use CrsRefusalKind::UnsupportedForm;

    let south_pole = if latitude_of_origin == 90.0 {
        false
    } else if latitude_of_origin == -90.0 {
        true
    } else {
        return Err(CrsRefusal::new(
            UnsupportedForm,
            format!(
                "a stereographic projection centered on latitude {latitude_of_origin} \
                 is oblique, and only a polar one (90 or -90) is placed"
            ),
        ));
    };
    // The projector is scaled by `k₀ = (1 + sin|φ_ts|) / 2`, so a
    // scale at the pole is the parallel that gives it, and only a
    // scale from 1/2 (the equator) to 1 (the pole) names one. A
    // parallel in the other hemisphere names a different projection
    // the projector, which reads `|φ_ts|`, cannot tell apart, so it
    // is refused rather than placed as its mirror.
    let lad = match true_scale {
        TrueScale::Parallel(lad) if lad == 0.0 || (lad < 0.0) == south_pole => lad,
        TrueScale::Parallel(lad) => {
            return Err(CrsRefusal::new(
                UnsupportedForm,
                format!(
                    "a polar stereographic projection on the {} pole with its true \
                     scale at latitude {lad}, in the other hemisphere, is not placed",
                    if south_pole { "south" } else { "north" }
                ),
            ));
        }
        TrueScale::PoleScale(k0) if (0.5..=1.0).contains(&k0) => (2.0 * k0 - 1.0).asin() * RAD2DEG,
        TrueScale::PoleScale(k0) => {
            return Err(CrsRefusal::new(
                UnsupportedForm,
                format!(
                    "a polar stereographic scale factor of {k0} at the pole is not \
                     placed; one from 0.5 to 1 is"
                ),
            ));
        }
    };
    Ok((south_pole, lad))
}

/// A geographic latitude, or a refusal when it is past a pole. One within
/// [`POLE_TOLERANCE_DEG`] of a pole is the pole.
fn latitude(lat: f64) -> Result<f64, CrsRefusal> {
    if lat.abs() <= 90.0 {
        Ok(lat)
    } else if lat.abs() <= 90.0 + POLE_TOLERANCE_DEG {
        Ok(90.0_f64.copysign(lat))
    } else {
        Err(CrsRefusal::new(
            CrsRefusalKind::Invalid,
            format!("a pixel center lies at latitude {lat}, past the pole"),
        ))
    }
}

/// The columns of a lat/lon or Mercator grid, which run west to east and go
/// at most once around the globe: the two families measure a column by its
/// eastward offset from the first.
fn check_columns(dx: f64, lon_first: f64, lon_last: f64) -> Result<(), CrsRefusal> {
    if dx < 0.0 {
        return Err(CrsRefusal::new(
            CrsRefusalKind::UnsupportedForm,
            "the raster's columns run east to west, which a lat/lon or Mercator grid does not \
             carry",
        ));
    }
    let span = lon_last - lon_first;
    if span > 360.0 {
        return Err(CrsRefusal::new(
            CrsRefusalKind::UnsupportedForm,
            format!("the raster's columns reach {span} degrees east, more than once around"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 6_371_229.0;

    fn area(x0: f64, dx: f64, y0: f64, dy: f64) -> RasterTransform {
        RasterTransform::from_coefficients([x0, dx, 0.0, y0, 0.0, dy], RasterType::PixelIsArea)
    }

    fn refusal(g: Result<GridGeometry, CrsRefusal>) -> CrsRefusalKind {
        g.expect_err("refused").kind()
    }

    #[test]
    fn pixel_is_area_places_the_first_center_half_a_pixel_in() {
        let crs = CrsParams::geographic(Earth::WGS84);
        let g = raster_geometry(&crs, &area(10.0, 1.0, 50.0, -1.0), 4, 3).unwrap();
        assert_eq!(g.forward(0, 0), Some((49.5, 10.5)));
        assert_eq!(g.forward(3, 2), Some((47.5, 13.5)));
    }

    #[test]
    fn pixel_is_point_places_the_first_center_at_the_tie_point() {
        let crs = CrsParams::geographic(Earth::WGS84);
        let t = RasterTransform::from_tie_point(
            (0.0, 0.0),
            (10.0, 50.0),
            (1.0, 1.0),
            RasterType::PixelIsPoint,
        );
        let g = raster_geometry(&crs, &t, 4, 3).unwrap();
        assert_eq!(g.forward(0, 0), Some((50.0, 10.0)));
        assert_eq!(g.forward(3, 2), Some((48.0, 13.0)));
    }

    #[test]
    fn a_tie_point_away_from_the_corner_places_the_same_grid() {
        let crs = CrsParams::geographic(Earth::WGS84);
        let at_corner = RasterTransform::from_tie_point(
            (0.0, 0.0),
            (10.0, 50.0),
            (0.5, 0.25),
            RasterType::PixelIsArea,
        );
        let inside = RasterTransform::from_tie_point(
            (4.0, 8.0),
            (12.0, 48.0),
            (0.5, 0.25),
            RasterType::PixelIsArea,
        );
        assert_eq!(
            raster_geometry(&crs, &at_corner, 9, 9),
            raster_geometry(&crs, &inside, 9, 9)
        );
    }

    #[test]
    fn a_negative_pixel_scale_is_a_south_up_raster() {
        let crs = CrsParams::geographic(Earth::WGS84);
        let t = RasterTransform::from_tie_point(
            (0.0, 0.0),
            (10.0, -20.0),
            (1.0, -1.0),
            RasterType::PixelIsArea,
        );
        let g = raster_geometry(&crs, &t, 2, 3).unwrap();
        // The first row is the southernmost, and rows step north.
        assert_eq!(g.forward(0, 0), Some((-19.5, 10.5)));
        assert_eq!(g.forward(0, 2), Some((-17.5, 10.5)));
    }

    #[test]
    fn a_model_transformation_reads_its_translation_from_the_fourth_column() {
        let crs = CrsParams::geographic(Earth::WGS84);
        #[rustfmt::skip]
        let m = [
            0.5, 0.0, 0.0, 47.5,
            0.0, -0.5, 0.0, -16.0,
            0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        let t = RasterTransform::from_model_transformation(&m, RasterType::PixelIsArea);
        let tie = RasterTransform::from_tie_point(
            (0.0, 0.0),
            (47.5, -16.0),
            (0.5, 0.5),
            RasterType::PixelIsArea,
        );
        assert_eq!(
            raster_geometry(&crs, &t, 7, 5),
            raster_geometry(&crs, &tie, 7, 5)
        );
    }

    #[test]
    fn rotation_shear_and_projection_are_refused() {
        let crs = CrsParams::geographic(Earth::WGS84);
        let rotated = RasterTransform::from_coefficients(
            [0.0, 1.0, 0.1, 0.0, 0.0, -1.0],
            RasterType::PixelIsArea,
        );
        assert_eq!(
            refusal(raster_geometry(&crs, &rotated, 4, 4)),
            CrsRefusalKind::RotatedTransform
        );
        let sheared = RasterTransform::from_coefficients(
            [0.0, 1.0, 0.0, 0.0, 0.1, -1.0],
            RasterType::PixelIsArea,
        );
        assert_eq!(
            refusal(raster_geometry(&crs, &sheared, 4, 4)),
            CrsRefusalKind::RotatedTransform
        );
        let mut m = [0.0; 16];
        (m[0], m[5], m[15], m[14]) = (1.0, -1.0, 1.0, 0.5);
        let projective = RasterTransform::from_model_transformation(&m, RasterType::PixelIsArea);
        assert_eq!(
            refusal(raster_geometry(&crs, &projective, 4, 4)),
            CrsRefusalKind::RotatedTransform
        );
        // Rounding in a writer is not a rotation.
        let rounded = RasterTransform::from_coefficients(
            [0.0, 1.0, 1e-15, 0.0, -1e-15, -1.0],
            RasterType::PixelIsArea,
        );
        assert!(raster_geometry(&crs, &rounded, 4, 4).is_ok());
    }

    #[test]
    fn an_ellipsoidal_conic_or_polar_stereographic_is_refused_until_1982() {
        let t = area(0.0, 1000.0, 0.0, -1000.0);
        for crs in [
            CrsParams::lambert_conformal_conic(Earth::WGS84, (33.0, 45.0), 40.0, -97.0),
            CrsParams::polar_stereographic(Earth::WGS84, 90.0, -45.0, 70.0),
            CrsParams::mercator(Earth::WGS84, 0.0, 0.0),
        ] {
            let err = raster_geometry(&crs, &t, 4, 4).unwrap_err();
            assert_eq!(err.kind(), CrsRefusalKind::Ellipsoidal, "{err}");
            assert!(err.reason().contains(crs.method_name()), "{err}");
        }
        // The same on a sphere is placed.
        for crs in [
            CrsParams::lambert_conformal_conic(Earth::sphere(R), (33.0, 45.0), 40.0, -97.0),
            CrsParams::polar_stereographic(Earth::sphere(R), 90.0, -45.0, 70.0),
            CrsParams::mercator(Earth::sphere(R), 0.0, 0.0),
        ] {
            assert!(
                raster_geometry(&crs, &t, 4, 4).is_ok(),
                "{}",
                crs.method_name()
            );
        }
    }

    #[test]
    fn an_unknown_method_is_refused_by_name() {
        let crs = CrsParams::other("Albers equal area");
        let err = raster_geometry(&crs, &area(0.0, 1.0, 0.0, -1.0), 4, 4).unwrap_err();
        assert_eq!(err.kind(), CrsRefusalKind::UnknownMethod);
        assert!(err.to_string().contains("Albers equal area"), "{err}");
    }

    #[test]
    fn numbers_that_describe_no_grid_are_refused() {
        let ll = CrsParams::geographic(Earth::WGS84);
        let kinds = [
            raster_geometry(&ll, &area(0.0, 1.0, 0.0, -1.0), 0, 4),
            raster_geometry(&ll, &area(0.0, 0.0, 0.0, -1.0), 4, 4),
            raster_geometry(&ll, &area(f64::NAN, 1.0, 0.0, -1.0), 4, 4),
            raster_geometry(&ll, &area(0.0, 1.0, 95.0, -1.0), 4, 4),
            raster_geometry(
                &CrsParams::transverse_mercator(Earth::ellipsoid(1.0, 2.0), 0.0, 0.0, 1.0),
                &area(0.0, 1.0, 0.0, -1.0),
                4,
                4,
            ),
            raster_geometry(
                &ll.clone().with_model_unit(0.0),
                &area(0.0, 1.0, 0.0, -1.0),
                4,
                4,
            ),
            // Past the Lambert azimuthal disc.
            raster_geometry(
                &CrsParams::lambert_azimuthal_equal_area(Earth::sphere(R), 0.0, 0.0),
                &area(3.0 * R, 1000.0, 0.0, -1000.0),
                4,
                4,
            ),
        ];
        for (n, g) in kinds.into_iter().enumerate() {
            assert_eq!(refusal(g), CrsRefusalKind::Invalid, "case {n}");
        }
    }

    #[test]
    fn east_to_west_or_more_than_a_turn_is_refused_for_lat_lon() {
        let ll = CrsParams::geographic(Earth::WGS84);
        assert_eq!(
            refusal(raster_geometry(&ll, &area(10.0, -1.0, 0.0, -1.0), 4, 4)),
            CrsRefusalKind::UnsupportedForm
        );
        assert_eq!(
            refusal(raster_geometry(&ll, &area(0.0, 1.0, 0.0, -1.0), 400, 4)),
            CrsRefusalKind::UnsupportedForm
        );
        // Exactly once around, as a global grid is, is placed.
        assert!(raster_geometry(&ll, &area(0.0, 1.0, 90.0, -1.0), 360, 180).is_ok());
    }

    #[test]
    fn an_oblique_stereographic_and_odd_scales_are_refused() {
        let t = area(0.0, 1000.0, 0.0, -1000.0);
        let sphere = Earth::sphere(R);
        for crs in [
            CrsParams::polar_stereographic(sphere, 60.0, 0.0, 60.0),
            CrsParams::polar_stereographic_with_scale(sphere, 90.0, 0.0, 1.2),
            // Below 1/2 no parallel gives the scale.
            CrsParams::polar_stereographic_with_scale(sphere, 90.0, 0.0, 0.49),
            CrsParams::polar_stereographic_with_scale(sphere, -90.0, 0.0, 0.2),
            // True scale in the other hemisphere from the pole.
            CrsParams::polar_stereographic(sphere, 90.0, 0.0, -60.0),
            CrsParams::polar_stereographic(sphere, -90.0, 0.0, 71.0),
            CrsParams::lambert_conformal_conic_with_scale(sphere, 40.0, -97.0, 0.99),
        ] {
            assert_eq!(
                refusal(raster_geometry(&crs, &t, 4, 4)),
                CrsRefusalKind::UnsupportedForm
            );
        }
        assert!(
            raster_geometry(
                &CrsParams::lambert_conformal_conic_with_scale(sphere, 40.0, -97.0, 1.0),
                &t,
                4,
                4
            )
            .is_ok()
        );
        // The ends of the scale's range, and true scale at the equator for
        // either pole, are placed.
        for crs in [
            CrsParams::polar_stereographic_with_scale(sphere, 90.0, 0.0, 0.5),
            CrsParams::polar_stereographic_with_scale(sphere, -90.0, 0.0, 1.0),
            CrsParams::polar_stereographic(sphere, 90.0, 0.0, 0.0),
            CrsParams::polar_stereographic(sphere, -90.0, 0.0, 0.0),
        ] {
            assert!(raster_geometry(&crs, &t, 4, 4).is_ok(), "{crs:?}");
        }
    }

    /// A parameter latitude past a pole names no place, whatever the method,
    /// so it is `Invalid`: the numbers are wrong, not a form this module
    /// leaves out. So is a Mercator parallel on a pole, where the cylinder
    /// has no scale (cos 90° = 0).
    #[test]
    fn a_parameter_latitude_past_a_pole_is_invalid() {
        let t = area(0.0, 1000.0, 0.0, -1000.0);
        let sphere = Earth::sphere(R);
        let cases = [
            CrsParams::lambert_azimuthal_equal_area(sphere, 95.0, 0.0),
            CrsParams::lambert_azimuthal_equal_area(Earth::WGS84, -90.5, 0.0),
            CrsParams::transverse_mercator(sphere, 95.0, 0.0, 1.0),
            CrsParams::transverse_mercator(Earth::WGS84, f64::NAN, 0.0, 1.0),
            CrsParams::polar_stereographic(sphere, 90.0, 0.0, 95.0),
            CrsParams::polar_stereographic(sphere, -90.0, 0.0, -95.0),
            CrsParams::polar_stereographic(sphere, 95.0, 0.0, 60.0),
            CrsParams::polar_stereographic_with_scale(sphere, -95.0, 0.0, 0.97),
            CrsParams::lambert_conformal_conic(sphere, (33.0, 95.0), 40.0, -97.0),
            CrsParams::lambert_conformal_conic(sphere, (33.0, 45.0), -91.0, -97.0),
            CrsParams::lambert_conformal_conic_with_scale(sphere, 92.0, -97.0, 1.0),
            CrsParams::mercator(sphere, 0.0, 90.0),
            CrsParams::mercator(sphere, 0.0, -90.0),
            CrsParams::mercator(sphere, 0.0, 120.0),
            // Checked before the figure of the Earth: a damaged number is
            // reported ahead of a form that is merely not placed.
            CrsParams::polar_stereographic(Earth::WGS84, 90.0, 0.0, 95.0),
        ];
        for crs in cases {
            let err = raster_geometry(&crs, &t, 4, 4).unwrap_err();
            assert_eq!(err.kind(), CrsRefusalKind::Invalid, "{crs:?}: {err}");
            assert_eq!(check_crs(&crs).unwrap_err().kind(), CrsRefusalKind::Invalid);
        }
        // On the pole itself every one of these but Mercator is a place.
        for crs in [
            CrsParams::lambert_azimuthal_equal_area(sphere, 90.0, 0.0),
            CrsParams::lambert_azimuthal_equal_area(sphere, -90.0, 0.0),
            CrsParams::polar_stereographic(sphere, 90.0, 0.0, 90.0),
            CrsParams::polar_stereographic(sphere, -90.0, 0.0, -90.0),
            CrsParams::mercator(sphere, 0.0, 89.0),
        ] {
            assert!(raster_geometry(&crs, &t, 4, 4).is_ok(), "{crs:?}");
        }
    }

    /// A parameter latitude converted from radians or grads misses the pole
    /// by rounding, and is the pole: not past it, and not short of it.
    #[test]
    fn a_parameter_latitude_a_rounding_from_a_pole_is_the_pole() {
        let t = area(0.0, 1000.0, 0.0, -1000.0);
        let sphere = Earth::sphere(R);
        // π/2 radians and 100 grads, by the EPSG dataset's unit sizes in
        // degrees (EPSG:9101 and 9105), as a GeoTIFF reader converts them.
        let from_radians = std::f64::consts::FRAC_PI_2 * 57.295_779_513_082_38;
        let from_grads = 100.0 * 0.899_999_999_999_999_9;
        assert!(
            from_radians > 90.0 && from_grads < 90.0,
            "{from_radians} {from_grads}"
        );
        for pole in [from_radians, from_grads, -from_radians, -from_grads] {
            for crs in [
                CrsParams::polar_stereographic(sphere, pole, 0.0, pole),
                CrsParams::polar_stereographic_with_scale(sphere, pole, 0.0, 0.97),
                CrsParams::lambert_azimuthal_equal_area(sphere, pole, 0.0),
            ] {
                assert!(raster_geometry(&crs, &t, 4, 4).is_ok(), "{crs:?}");
            }
            assert_eq!(
                CrsParams::polar_stereographic(sphere, pole, 0.0, pole),
                CrsParams::polar_stereographic(
                    sphere,
                    90.0_f64.copysign(pole),
                    0.0,
                    90.0_f64.copysign(pole)
                ),
            );
            // A Mercator parallel a rounding from the pole is on it.
            let err =
                raster_geometry(&CrsParams::mercator(sphere, 0.0, pole), &t, 4, 4).unwrap_err();
            assert!(err.to_string().contains("on the pole"), "{err}");
        }
        // Further off is not rounding.
        let crs = CrsParams::lambert_azimuthal_equal_area(sphere, 90.000_001, 0.0);
        assert_eq!(check_crs(&crs).unwrap_err().kind(), CrsRefusalKind::Invalid);
    }

    /// EPSG method 9829 (polar stereographic, variant B) names its pole by
    /// the latitude of origin, so true scale on the equator is a valid
    /// parameter for either pole, and a south-pole projection stated that
    /// way is placed on the south pole. PROJ 9.7.1 (and 9.8.1, per the #1978
    /// review) puts `+proj=stere +lat_0=-90 +lat_ts=0` on the north pole
    /// instead, so GDAL does too; this is a known divergence from PROJ,
    /// recorded in the GeoTIFF and NetCDF fixture `NOTICE.md` files.
    #[test]
    fn a_south_pole_stereographic_true_at_the_equator_is_on_the_south_pole() {
        let sphere = Earth::sphere(R);
        // A 3 x 3 grid of 1 km pixels centered on the projection's origin.
        let t = area(-1500.0, 1000.0, 1500.0, -1000.0);
        let south = raster_geometry(
            &CrsParams::polar_stereographic(sphere, -90.0, 0.0, 0.0),
            &t,
            3,
            3,
        )
        .unwrap();
        let (lat, _) = south.forward(1, 1).unwrap();
        assert!((lat + 90.0).abs() < 1e-9, "the middle is at {lat}, not -90");
        let (corner, _) = south.forward(0, 0).unwrap();
        assert!(corner < -89.9, "a corner is at {corner}");
        let north = raster_geometry(
            &CrsParams::polar_stereographic(sphere, 90.0, 0.0, 0.0),
            &t,
            3,
            3,
        )
        .unwrap();
        assert!((north.forward(1, 1).unwrap().0 - 90.0).abs() < 1e-9);
    }

    #[test]
    fn a_pole_scale_is_the_parallel_that_gives_it() {
        // k₀ = (1 + sin 60°) / 2.
        let k0 = (1.0 + (60.0 * DEG2RAD).sin()) / 2.0;
        let t = area(-1.0e6, 1.0e5, 1.0e6, -1.0e5);
        let sphere = Earth::sphere(R);
        for pole in [90.0, -90.0] {
            let by_scale = raster_geometry(
                &CrsParams::polar_stereographic_with_scale(sphere, pole, 10.0, k0),
                &t,
                5,
                5,
            )
            .unwrap();
            let by_parallel = raster_geometry(
                &CrsParams::polar_stereographic(sphere, pole, 10.0, 60.0_f64.copysign(pole)),
                &t,
                5,
                5,
            )
            .unwrap();
            for (i, j) in [(0, 0), (4, 4)] {
                let (a, b) = (
                    by_scale.forward(i, j).unwrap(),
                    by_parallel.forward(i, j).unwrap(),
                );
                assert!(
                    (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
                    "{a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn the_model_unit_scales_the_transform_and_the_false_origin() {
        let sphere = Earth::sphere(R);
        let in_m = CrsParams::lambert_conformal_conic(sphere, (33.0, 45.0), 40.0, -97.0)
            .with_false_origin(500_000.0, 300_000.0);
        let in_km = in_m
            .clone()
            .with_false_origin(500.0, 300.0)
            .with_model_unit(1000.0);
        let m = raster_geometry(&in_m, &area(-1.5e6, 5e5, 1e6, -5e5), 7, 5).unwrap();
        let km = raster_geometry(&in_km, &area(-1.5e3, 5e2, 1e3, -5e2), 7, 5).unwrap();
        for (i, j) in [(0, 0), (6, 4)] {
            let (a, b) = (m.forward(i, j).unwrap(), km.forward(i, j).unwrap());
            assert!(
                (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
                "{a:?} {b:?}"
            );
        }
    }

    #[test]
    fn an_inverse_flattening_of_zero_is_a_sphere() {
        assert!(Earth::from_inverse_flattening(R, 0.0).is_sphere());
        assert!(!Earth::from_inverse_flattening(6_378_137.0, 298.257_223_563).is_sphere());
        assert_eq!(
            Earth::from_inverse_flattening(6_378_137.0, 298.257_223_563),
            Earth::WGS84
        );
    }
}
