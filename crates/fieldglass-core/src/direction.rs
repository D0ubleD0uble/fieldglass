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
//!
//! A statistic of a direction keeps its units and often its name. A
//! variable's CF `cell_methods` says which statistic it is, and
//! [`cell_methods_keep_a_bearing`] reads it: a mean or a maximum of
//! bearings is a bearing, a standard deviation of them is not.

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

/// The CF cell methods (CF Appendix E) whose result over a direction is
/// still a bearing: a value at a point, or a mean, maximum, minimum, median
/// or mode of bearings. Every other method makes the field a statistic that
/// is not a value of its parameter, such as a `standard_deviation`,
/// `variance`, `range` or `sum` of a direction, which keeps the degrees and
/// the name but is not a bearing. A method this list does not name counts as
/// one of those, so a field is drawn as a direction only when every method
/// says it still is one.
pub const BEARING_CELL_METHODS: &[&str] =
    &["point", "mean", "maximum", "minimum", "median", "mode"];

/// The methods a CF `cell_methods` attribute names, in order and lowercase:
/// `"time: mean area: standard_deviation"` names `mean` and
/// `standard_deviation`.
///
/// Read by CF §7.3: one or more `name:` words, then the method, then any of
/// `where type`, `over type`, `within period` or `over period`, then the next
/// `name:`. A comment in parentheses, such as `(interval: 1 hr)`, is not part
/// of it and is skipped, colons and all. A `name:method` written without its
/// space is read as `name: method`.
#[must_use]
pub fn cell_methods(attribute: &str) -> Vec<String> {
    // Parenthesized comments out first: they hold `name:`-like words of
    // their own (`interval: 1 hr`). An unclosed one runs to the end.
    let mut text = String::with_capacity(attribute.len());
    let mut depth = 0usize;
    for c in attribute.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => text.push(c),
            _ => {}
        }
    }
    let mut methods = Vec::new();
    // Whether the last word was a `name:`, so the next plain word is the
    // method rather than a `where`/`over`/`within` qualifier.
    let mut after_name = false;
    for word in text.split_whitespace() {
        let rest = match word.rfind(':') {
            Some(i) => {
                after_name = true;
                &word[i + 1..]
            }
            None => word,
        };
        if after_name && !rest.is_empty() {
            methods.push(rest.to_ascii_lowercase());
            after_name = false;
        }
    }
    methods
}

/// Whether a CF `cell_methods` attribute leaves a direction a bearing: every
/// method it names is one of [`BEARING_CELL_METHODS`]. An attribute that
/// names no method (blank, or only comments) leaves it one. One with a
/// comment left unclosed does not: what follows the `(` may be a method
/// [`cell_methods`] cannot see, so it fails closed.
#[must_use]
pub fn cell_methods_keep_a_bearing(attribute: &str) -> bool {
    let mut depth = 0usize;
    for c in attribute.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth == 0
        && cell_methods(attribute)
            .iter()
            .all(|m| BEARING_CELL_METHODS.contains(&m.as_str()))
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

    #[test]
    fn cell_methods_are_read_name_by_name() {
        assert_eq!(cell_methods("time: mean"), ["mean"]);
        assert_eq!(
            cell_methods("area: time: mean where sea_ice over sea time: standard_deviation"),
            ["mean", "standard_deviation"]
        );
        assert_eq!(
            cell_methods("time: mean within years time: maximum over years"),
            ["mean", "maximum"]
        );
        // A comment's colons are not names.
        assert_eq!(
            cell_methods("time: point (interval: 1 hr comment: sampled) area: variance"),
            ["point", "variance"]
        );
        assert_eq!(cell_methods("time:Mean"), ["mean"]);
        assert_eq!(cell_methods(""), Vec::<String>::new());
        assert_eq!(cell_methods("(only a comment: here)"), Vec::<String>::new());
    }

    #[test]
    fn only_the_listed_methods_keep_a_bearing() {
        for kept in [
            "",
            "time: point",
            "time: mean",
            "area: maximum time: minimum",
            "time: median (interval: 6 hours)",
            "time: mode",
        ] {
            assert!(cell_methods_keep_a_bearing(kept), "{kept:?}");
        }
        for lost in [
            "time: standard_deviation",
            "time: variance",
            "time: range",
            "time: sum",
            "time: anomaly",
            "time: root_mean_square",
            "time: mean area: standard_deviation",
            "time: something_new",
            // An unclosed comment may hide a method: fail closed.
            "time: mean (interval: 1 hr area: standard_deviation",
        ] {
            assert!(!cell_methods_keep_a_bearing(lost), "{lost:?}");
        }
    }
}
