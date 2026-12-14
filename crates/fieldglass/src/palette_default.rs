//! The palette a field is drawn with when the user has chosen none (#1972).
//!
//! Viridis over the data's own range suits most fields and misleads two kinds:
//!
//! - **A difference** (A − B or B − A, a Compare map). Its zero means "no
//!   change", and viridis over the data's range gives zero no color of its
//!   own: equal changes up and down don't look opposite. It is drawn with
//!   cmocean's diverging `balance`, over a range symmetric about 0 (±the
//!   largest absolute value), so 0 takes the map's neutral middle.
//! - **A direction**, such as the direction a wind blows from. On a ramp, 359°
//!   and 1° sit at opposite ends. It is drawn with cmocean's cyclic `phase`
//!   over 0–360°, whose two ends are one color. Which fields are directions
//!   is [`fieldglass_core::direction`]'s rule: degree units, and a CF
//!   `standard_name` or GRIB parameter name with the word `direction`.
//!
//! Every other field has no default of its own and is drawn as before. A
//! combine other than a difference (a sum, a mean, a ratio) has none either,
//! even of two directions: a mean of two bearings taken as numbers is not a
//! bearing. Which variables want which palette in general is #1063's, and not
//! this rule's.
//!
//! The rule is here so every host agrees (ADR-0006): the Node addon and the
//! browser module both answer with [`default_palette`]. What a host does with
//! the answer is [`PaletteDefault::apply_to_render`]: the user's own choice wins, the
//! colormap and the range each on their own.

use crate::Error;
use crate::api::{PaletteDefault, PaletteReason};
use crate::render::RenderOptions;
use crate::session::PaletteOptions;

/// What [`default_palette`] reads about a field: its units, its CF
/// `standard_name`, the name its GRIB parameter table gives it, and the
/// combine that made it, each `None` when there is none.
///
/// A host fills it from what it already holds: `MessageInfo::units` and
/// `MessageInfo::parameter` for a GRIB message, `VariableInfo::units` and
/// `VariableInfo::standard_name` for a variable, and the Compare operation's
/// wire tag when the map is a combine.
///
/// `#[non_exhaustive]`: build one with [`Default`] and the `with_*` setters.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[non_exhaustive]
pub struct PaletteSubject {
    /// The field's units, as the message or the variable states them.
    pub units: Option<String>,
    /// The variable's CF `standard_name`. A GRIB message has none.
    pub standard_name: Option<String>,
    /// The parameter's name, as its GRIB table gives it
    /// (`MessageInfo::parameter`). A NetCDF `long_name` is not one: it is
    /// free text, and is not read.
    pub parameter: Option<String>,
    /// The combine the field came from, as one of the `value` tags
    /// `fieldglass::combine_ops` lists (`"a_minus_b"`), or `None` for a field
    /// as read. A combine's result is judged by the combine alone.
    pub combine_op: Option<String>,
}

crate::vocabulary::with_setters!(PaletteSubject {
    Some units: String => with_units,
    Some standard_name: String => with_standard_name,
    Some parameter: String => with_parameter,
    Some combine_op: String => with_combine_op,
});

/// The colormap a difference is drawn with.
const DIFFERENCE_COLORMAP: &str = "balance";
/// The colormap a direction is drawn with.
const DIRECTION_COLORMAP: &str = "phase";

/// The palette `subject` is drawn with when the user has chosen none, or
/// `None` when it has no default of its own and is drawn as any field is. See
/// the module docs for the rule.
///
/// # Errors
///
/// [`Error::InvalidOption`] when [`PaletteSubject::combine_op`] is not a tag
/// this build knows, naming the nearest one, and for any tag in a build
/// without the `analysis` feature, which combines nothing.
pub fn default_palette(subject: &PaletteSubject) -> Result<Option<PaletteDefault>, Error> {
    if let Some(tag) = subject.combine_op.as_deref() {
        return Ok(is_difference(tag)?.then(|| PaletteDefault {
            colormap: DIFFERENCE_COLORMAP.to_string(),
            reason: PaletteReason::Difference,
            range_min: None,
            range_max: None,
            range_center: Some(0.0),
            note: "diverging, centered on 0: difference".to_string(),
        }));
    }
    let direction = fieldglass_core::direction::is_direction(
        subject.units.as_deref(),
        subject.standard_name.as_deref(),
        subject.parameter.as_deref(),
    );
    Ok(direction.then(|| PaletteDefault {
        colormap: DIRECTION_COLORMAP.to_string(),
        reason: PaletteReason::Direction,
        range_min: Some(0.0),
        range_max: Some(360.0),
        range_center: None,
        note: "cyclic: direction".to_string(),
    }))
}

/// Whether the combine `tag` names is a difference, A − B or B − A.
#[cfg(feature = "analysis")]
fn is_difference(tag: &str) -> Result<bool, Error> {
    use fieldglass_core::CombineOp;
    Ok(matches!(
        crate::combine::op_from_wire(tag)?,
        CombineOp::Difference | CombineOp::ReverseDifference
    ))
}

/// A build without `analysis` combines nothing, so it knows no tag.
#[cfg(not(feature = "analysis"))]
fn is_difference(tag: &str) -> Result<bool, Error> {
    Err(Error::invalid_option(format!(
        "this build combines no fields (the `analysis` feature is off), so the combine op \
         {tag:?} names nothing"
    )))
}

impl PaletteDefault {
    /// Render options with this default applied where the user has not
    /// chosen: the colormap when `options` names none (neither
    /// [`colormap`](RenderOptions::colormap) nor
    /// [`colormap_table`](RenderOptions::colormap_table)), and the range when
    /// it gives neither end and no center and the scale is linear. A choice
    /// of the user's is kept whole: one range end given takes the other from
    /// the data, as it would for any field, rather than from this default.
    /// A log10 scale is a choice about the range too, and this default's
    /// ranges (0 to 360, or centered on 0) have no logarithm at their low
    /// end, so under one the range is left to the data.
    #[must_use]
    pub fn apply_to_render(&self, mut options: RenderOptions) -> RenderOptions {
        (
            options.colormap,
            options.range_min,
            options.range_max,
            options.range_center,
        ) = self.fill(
            options.colormap.take(),
            options.colormap_table.is_some(),
            [options.range_min, options.range_max, options.range_center],
            options.scale_mode.is_logarithmic(),
        );
        options
    }

    /// [`apply_to_render`](Self::apply_to_render) for the options
    /// `Session::render` and `Session::palette` take, by the same rule.
    #[must_use]
    pub fn apply_to_palette(&self, mut options: PaletteOptions) -> PaletteOptions {
        (options.colormap, options.min, options.max, options.center) = self.fill(
            options.colormap.take(),
            options.colormap_table.is_some(),
            [options.min, options.max, options.center],
            options.scale.is_logarithmic(),
        );
        options
    }

    /// The colormap and the range ends after this default fills what the
    /// user left unset: the one rule both `apply_to_*` follow.
    fn fill(
        &self,
        colormap: Option<String>,
        table: bool,
        range: [Option<f64>; 3],
        log10: bool,
    ) -> (Option<String>, Option<f64>, Option<f64>, Option<f64>) {
        let colormap = if colormap.is_none() && !table {
            Some(self.colormap.clone())
        } else {
            colormap
        };
        let [min, max, center] = if !log10 && range.iter().all(Option::is_none) {
            [self.range_min, self.range_max, self.range_center]
        } else {
            range
        };
        (colormap, min, max, center)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Projection;
    use fieldglass_core::warp::Resampling;

    fn subject() -> PaletteSubject {
        PaletteSubject::default()
    }

    #[cfg(feature = "analysis")]
    #[test]
    fn a_difference_is_balance_centered_on_zero_either_way_round() {
        for tag in ["a_minus_b", "b_minus_a"] {
            let d = default_palette(&subject().with_combine_op(tag.into()))
                .expect("a known op")
                .expect("a difference has a default");
            assert_eq!(d.colormap, "balance");
            assert_eq!(d.reason, PaletteReason::Difference);
            assert_eq!(
                (d.range_min, d.range_max, d.range_center),
                (None, None, Some(0.0))
            );
        }
    }

    #[cfg(feature = "analysis")]
    #[test]
    fn other_combines_have_none_even_of_directions() {
        let direction = subject()
            .with_units("degree".into())
            .with_standard_name("wind_from_direction".into());
        for tag in ["a_plus_b", "mean", "ratio"] {
            assert_eq!(
                default_palette(&direction.clone().with_combine_op(tag.into())).expect("known"),
                None,
                "{tag}"
            );
        }
    }

    #[cfg(feature = "analysis")]
    #[test]
    fn an_unknown_combine_is_refused_not_read_as_none() {
        let err = default_palette(&subject().with_combine_op("a_minus_c".into()))
            .expect_err("an unknown tag");
        assert!(matches!(err, Error::InvalidOption { .. }), "{err:?}");
        assert!(
            err.to_string().contains("a_minus_b"),
            "names the nearest: {err}"
        );
    }

    #[cfg(not(feature = "analysis"))]
    #[test]
    fn a_build_that_combines_nothing_refuses_every_combine() {
        for tag in ["a_minus_b", "mean"] {
            let err = default_palette(&subject().with_combine_op(tag.into()))
                .expect_err("no op is known");
            assert_eq!(err.code(), "invalid_option");
            assert!(err.to_string().contains("analysis"), "{err}");
        }
    }

    #[test]
    fn a_direction_is_phase_over_the_circle() {
        for s in [
            subject()
                .with_units("degree true".into())
                .with_parameter("Wind direction (from which blowing)".into()),
            subject()
                .with_units("degree".into())
                .with_standard_name("wind_from_direction".into()),
        ] {
            let d = default_palette(&s)
                .expect("no combine")
                .expect("a direction");
            assert_eq!(d.colormap, "phase");
            assert_eq!(d.reason, PaletteReason::Direction);
            assert_eq!(
                (d.range_min, d.range_max, d.range_center),
                (Some(0.0), Some(360.0), None)
            );
        }
    }

    #[test]
    fn any_other_field_has_none() {
        for s in [
            subject(),
            subject()
                .with_units("K".into())
                .with_parameter("Temperature".into()),
            subject()
                .with_units("degrees_north".into())
                .with_standard_name("latitude".into()),
            subject()
                .with_units("radian".into())
                .with_standard_name("wind_from_direction".into()),
        ] {
            assert_eq!(default_palette(&s).expect("no combine"), None, "{s:?}");
        }
    }

    #[cfg(feature = "analysis")]
    #[test]
    fn every_default_names_a_registered_colormap() {
        for s in [
            subject().with_combine_op("a_minus_b".into()),
            subject()
                .with_units("deg".into())
                .with_parameter("Wind direction".into()),
        ] {
            let d = default_palette(&s).expect("known").expect("a default");
            assert!(
                fieldglass_core::colormap::Colormap::by_name(&d.colormap).is_some(),
                "{d:?}"
            );
        }
    }

    #[cfg(feature = "analysis")]
    #[test]
    fn apply_fills_only_what_the_user_left_unset() {
        let diff = default_palette(&subject().with_combine_op("a_minus_b".into()))
            .expect("known")
            .expect("default");
        let dir = default_palette(
            &subject()
                .with_units("deg".into())
                .with_parameter("Wind direction".into()),
        )
        .expect("known")
        .expect("default");
        let base = RenderOptions::new(Projection::Source, Resampling::Nearest);

        // Nothing chosen: both halves applied.
        let o = diff.apply_to_render(base.clone());
        assert_eq!(o.colormap.as_deref(), Some("balance"));
        assert_eq!(
            (o.range_min, o.range_max, o.range_center),
            (None, None, Some(0.0))
        );
        let o = dir.apply_to_render(base.clone());
        assert_eq!(o.colormap.as_deref(), Some("phase"));
        assert_eq!(
            (o.range_min, o.range_max, o.range_center),
            (Some(0.0), Some(360.0), None)
        );

        // A colormap chosen, by name or as a table: kept, the range still
        // applied.
        let named = base
            .clone()
            .with_colormap(crate::ColormapChoice::Named("viridis".into()));
        let o = diff.apply_to_render(named);
        assert_eq!(o.colormap.as_deref(), Some("viridis"));
        assert_eq!(o.range_center, Some(0.0));
        let table = base
            .clone()
            .with_colormap(crate::ColormapChoice::Table(vec![0; 768]));
        let o = dir.apply_to_render(table);
        assert_eq!(o.colormap, None);
        assert_eq!((o.range_min, o.range_max), (Some(0.0), Some(360.0)));

        // A log10 scale: the colormap still, the range left to the data.
        for d in [&diff, &dir] {
            let o = d.apply_to_render(
                base.clone()
                    .with_scale_mode(fieldglass_core::ScaleMode::Log10),
            );
            assert_eq!(o.colormap.as_deref(), Some(d.colormap.as_str()));
            assert_eq!(
                (o.range_min, o.range_max, o.range_center),
                (None, None, None)
            );
            let p = d.apply_to_palette(
                PaletteOptions::default().with_scale(fieldglass_core::ScaleMode::Log10),
            );
            assert_eq!((p.min, p.max, p.center), (None, None, None));
            let p = d.apply_to_palette(PaletteOptions::default());
            assert_eq!(
                (p.colormap.as_deref(), p.min, p.max, p.center),
                (
                    Some(d.colormap.as_str()),
                    d.range_min,
                    d.range_max,
                    d.range_center
                )
            );
        }

        // Any part of a range chosen: the range is the user's, whole.
        for chosen in [
            base.clone().with_range_min(-2.0),
            base.clone().with_range_max(5.0),
            base.clone().with_range_center(1.0),
        ] {
            let o = dir.apply_to_render(chosen.clone());
            assert_eq!(
                (o.range_min, o.range_max, o.range_center),
                (chosen.range_min, chosen.range_max, chosen.range_center)
            );
            assert_eq!(o.colormap.as_deref(), Some("phase"));
            let o = diff.apply_to_render(chosen.clone());
            assert_eq!(
                (o.range_min, o.range_max, o.range_center),
                (chosen.range_min, chosen.range_max, chosen.range_center)
            );
        }
    }
}
