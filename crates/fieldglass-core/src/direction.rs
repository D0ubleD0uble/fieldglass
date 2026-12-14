//! Functions that tell whether a field is a direction, such as the direction
//! a wind blows from, read from its units and its name (#1972).
//!
//! A direction is an angle on a circle: 359° is next to 1°, not at the far
//! end of the scale from it. A host draws one with a cyclic colormap, so it
//! needs to know which fields are directions. Nothing about the numbers says
//! so. What says so is the field's units and name, so this reads them.
//!
//! # The rule
//!
//! A field is a direction when both of these hold:
//!
//! - its units are degrees of angle ([`is_degree_unit`]): `degree`, `degrees`,
//!   `deg`, `°` or `arc_degree`, each optionally followed by `true`, as the
//!   GRIB tables write a bearing from true north (`degree true`, `deg true`,
//!   and `degrees (true)` in some NetCDF files). Latitude and
//!   longitude units such as `degrees_north` are not angles of this kind and
//!   do not count, and neither do radians: a host draws a direction over
//!   0–360, and a field in radians would need another range.
//! - its CF `standard_name`, or the name its GRIB parameter table gives it,
//!   names a direction ([`names_a_direction`]): it has the word `direction`,
//!   as `wind_from_direction`, `sea_water_velocity_to_direction`,
//!   `Wind direction (from which blowing)` (GRIB2 0-2-0, WDIR) and
//!   `Primary wave direction` do, and no word that makes it a statistic of a
//!   direction rather than a direction ([`STATISTIC_WORDS`]), such as the
//!   `Standard deviation of wind direction`, which is a spread in degrees
//!   and not a bearing.
//!
//! The rule reads names rather than a list of codes for the reason
//! [`vector_pair`](crate::vector_pair) does: one rule covers every table
//! Fieldglass carries, including entries a table update adds. The GRIB1 and
//! GRIB2 crates sweep their tables with it, so a name the rule reads wrongly
//! shows up there.
//!
//! The caller chooses which names to pass. The `fieldglass` crate's default
//! palette passes a NetCDF `long_name` as the second name when a variable has
//! no `standard_name`, so ERA5's `mwd` (`Mean wave direction`, `Degree
//! true`) is a direction.

/// Words that make a name a statistic of a direction rather than a direction:
/// a spread or a width in degrees is not a bearing, and 359 of it is not next
/// to 1.
pub const STATISTIC_WORDS: &[&str] = &[
    "deviation",
    "spread",
    "width",
    "variance",
    "covariance",
    "error",
    "uncertainty",
    "difference",
    "change",
    "shear",
];

/// Whether `units` are degrees of angle: `degree`, `degrees`, `deg`, `°` or
/// `arc_degree`, each optionally followed by `true` (`degree true`, `deg
/// true`, `degrees (true)`), compared ignoring case and the spaces,
/// underscores or parentheses between the words.
///
/// `degrees_north`, `degrees_east` and the other CF latitude and longitude
/// spellings are not, and neither is `radian`.
#[must_use]
pub fn is_degree_unit(units: &str) -> bool {
    let lower = units.trim().to_ascii_lowercase();
    let mut words = lower
        .split(|c: char| c.is_whitespace() || matches!(c, '_' | '(' | ')'))
        .filter(|w| !w.is_empty())
        .peekable();
    // UDUNITS' `arc_degree`.
    words.next_if_eq(&"arc");
    let Some(unit) = words.next() else {
        return false;
    };
    if !matches!(unit, "degree" | "degrees" | "deg" | "°") {
        return false;
    }
    matches!(
        (words.next(), words.next()),
        (None, _) | (Some("true"), None)
    )
}

/// Whether `name` (a CF `standard_name` or a GRIB parameter name) names a
/// direction: it has the word `direction`, compared ignoring case, and none
/// of the [`STATISTIC_WORDS`]. Anything but a letter or a digit separates
/// words, so `wind_from_direction` and `Wind direction` both count, and
/// `Directional width` does not.
#[must_use]
pub fn names_a_direction(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let mut words = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty());
    let mut direction = false;
    for word in words.by_ref() {
        if STATISTIC_WORDS.contains(&word) {
            return false;
        }
        direction |= word == "direction";
    }
    direction
}

/// Whether a field is a direction, by [the rule](self#the-rule): its `units`
/// are degrees, and its `standard_name` or its GRIB `parameter` name names a
/// direction. Each is `None` when the field states none.
#[must_use]
pub fn is_direction(
    units: Option<&str>,
    standard_name: Option<&str>,
    parameter: Option<&str>,
) -> bool {
    units.is_some_and(is_degree_unit)
        && (standard_name.is_some_and(names_a_direction)
            || parameter.is_some_and(names_a_direction))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degree_units_are_read_in_every_spelling_the_tables_use() {
        for units in [
            "degree",
            "degrees",
            "deg",
            "°",
            "degree true",
            "deg true",
            "Degree true",
            "degrees true",
            "degree_true",
            " degrees ",
            "degrees (true)",
            "Degree (true)",
            "arc_degree",
            "arc degree",
        ] {
            assert!(is_degree_unit(units), "{units:?}");
        }
        for units in [
            "",
            "degrees_north",
            "degrees_east",
            "degree_N",
            "degree north",
            "radian",
            "rad",
            "K",
            "m s-1",
            "degC",
            "degree true north",
            "arc",
            "arc_second",
            "degrees (north)",
        ] {
            assert!(!is_degree_unit(units), "{units:?}");
        }
    }

    #[test]
    fn direction_names_are_read_by_the_word_and_statistics_are_not() {
        for name in [
            "wind_from_direction",
            "wind_to_direction",
            "sea_water_velocity_to_direction",
            "sea_surface_wave_from_direction",
            "direction_of_sea_ice_velocity",
            "Wind direction (from which blowing)",
            "Wind direction",
            "Primary wave direction",
            "10-metre wind direction over waves",
        ] {
            assert!(names_a_direction(name), "{name:?}");
        }
        for name in [
            "Directional width of wind waves",
            "Wave directional width",
            "Standard deviation of wind direction",
            "sea_surface_wave_directional_spread",
            "Wind speed",
            "eastward_wind",
            "",
        ] {
            assert!(!names_a_direction(name), "{name:?}");
        }
    }

    #[test]
    fn a_direction_needs_degree_units_and_a_direction_name() {
        assert!(is_direction(
            Some("degree"),
            Some("wind_from_direction"),
            None
        ));
        assert!(is_direction(
            Some("degree true"),
            None,
            Some("Wind direction (from which blowing)")
        ));
        // Either name is enough.
        assert!(is_direction(
            Some("deg"),
            Some("unknown"),
            Some("Peak wave direction")
        ));
        // Without degree units, a direction name is not enough, and the other
        // way round.
        assert!(!is_direction(
            Some("radian"),
            Some("wind_from_direction"),
            None
        ));
        assert!(!is_direction(None, Some("wind_from_direction"), None));
        assert!(!is_direction(
            Some("degree"),
            Some("latitude"),
            Some("Latitude")
        ));
        assert!(!is_direction(Some("degree"), None, None));
    }
}
