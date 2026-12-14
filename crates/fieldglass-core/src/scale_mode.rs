//! [`ScaleMode`], on its own so that `analysis` has it without `render`
//! (#1075).
//!
//! Contours take a scale as well as the painter does: it decides which color
//! ranges they may be spaced over. The painter's own use of it, the transform
//! into the space a ramp interpolates over, stays in
//! [`colormap`](crate::colormap), where this type is also re-exported.

use crate::unknown_name::UnknownName;

/// How a value maps onto its `[0, 1]` colormap position: `Linear` spreads the
/// range evenly, `Log10` spreads `log10(value)` evenly so quantities spanning
/// orders of magnitude (precipitation, AOD, chlorophyll) get resolvable color
/// across their whole range. Under `Log10` a non-positive value has no
/// logarithm and paints as missing (see `colormap::scale_position`).
///
/// `#[non_exhaustive]`, so a later release can add a scale without a breaking
/// change. A caller that transforms values itself, as a shader host does,
/// calls `ScaleMode::transform` rather than matching on the mode.
///
/// Parsed from its [`as_str`](Self::as_str) name by [`FromStr`](std::str::FromStr),
/// which refuses any other name with an [`UnknownName`] that suggests the
/// nearest one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum ScaleMode {
    /// Color position is the value's position in the range.
    #[default]
    Linear,
    /// Color position is `log10(value)`'s position in the range; a
    /// non-positive value paints as missing.
    Log10,
}

impl ScaleMode {
    /// Every scale, in the order a picker lists them.
    pub const ALL: &'static [ScaleMode] = &[ScaleMode::Linear, ScaleMode::Log10];

    /// Stable lowercase tag for the napi / UI layer — the wire value.
    pub fn as_str(&self) -> &'static str {
        match self {
            ScaleMode::Linear => "linear",
            ScaleMode::Log10 => "log10",
        }
    }

    /// Whether this scale places a value by its logarithm. Under one, a value
    /// at or below zero has no place, and a range centered on a value is
    /// symmetric in the logarithm, whatever its base.
    ///
    /// What a color-range rule asks of a scale, so a scale a later release
    /// adds is answered here rather than taken as linear by a comparison with
    /// [`ScaleMode::Log10`].
    pub fn is_logarithmic(self) -> bool {
        match self {
            ScaleMode::Linear => false,
            ScaleMode::Log10 => true,
        }
    }
}

impl std::str::FromStr for ScaleMode {
    type Err = UnknownName;

    /// The scale an [`as_str`](Self::as_str) name names. Exact: `"Log10"` is
    /// refused, with `"log10"` suggested.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|s| s.as_str() == name)
            .ok_or_else(|| {
                UnknownName::new(
                    "scale mode",
                    name,
                    &Self::ALL.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    // `ALL` is a slice: a count in its type would make a new variant a
    // breaking change (#2082). The bound is on the exact type, so an
    // array, which `&[T]` would accept by coercion, fails to compile.
    const _: () = {
        trait Slice {}
        impl<E> Slice for &'static [E] {}
        const fn pin<S: Slice + Copy>(_: S) {}
        pin(ScaleMode::ALL);
    };

    use super::*;

    #[test]
    fn every_scale_parses_from_its_own_name() {
        for s in ScaleMode::ALL.iter().copied() {
            assert_eq!(s.as_str().parse::<ScaleMode>(), Ok(s));
        }
    }

    #[test]
    fn another_name_is_refused_with_the_nearest() {
        let e = "Log10".parse::<ScaleMode>().expect_err("case matters");
        assert_eq!(e.suggestion(), Some("log10"));
        assert_eq!(e.what(), "scale mode");
        let e = "".parse::<ScaleMode>().expect_err("empty");
        assert_eq!(e.suggestion(), None);
    }
}
