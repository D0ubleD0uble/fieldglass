//! A name a fixed vocabulary does not hold, and the one it probably meant
//! (#1075).
//!
//! Every option a host sends as a string (a projection, a scale, a
//! resampling method, a combine operation) is a choice from a short list. A
//! name outside the list is refused rather than read as the default, and the
//! refusal names the nearest entry when the name is close enough to be a slip:
//! `"lg10"` is answered with `"log10"`, `"Bilinear"` with `"bilinear"`.
//!
//! Dependency free, and in `core` because the vocabularies are: `ScaleMode`
//! and `Resampling` are parsed here, and the umbrella's own enums word their
//! refusals the same way through this type.

use crate::error::quoted;

/// A name that is not one of the `expected` ones.
///
/// [`Display`](std::fmt::Display) words the refusal for a person: the name as
/// given, the nearest expected one when there is a near one, and the whole
/// list. A program reads [`suggestion`](Self::suggestion) and
/// [`expected`](Self::expected) instead of parsing that text.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnknownName {
    what: &'static str,
    given: String,
    expected: Vec<&'static str>,
    suggestion: Option<&'static str>,
}

impl UnknownName {
    /// `given` refused as a `what` (`"projection"`, `"scale mode"`), whose
    /// accepted names are `expected`.
    #[must_use]
    pub fn new(what: &'static str, given: &str, expected: &[&'static str]) -> Self {
        Self {
            what,
            given: given.to_string(),
            expected: expected.to_vec(),
            suggestion: nearest(given, expected),
        }
    }

    /// What kind of name was asked for, such as `"projection"`.
    #[must_use]
    pub fn what(&self) -> &'static str {
        self.what
    }

    /// The name as it was given.
    #[must_use]
    pub fn given(&self) -> &str {
        &self.given
    }

    /// Every name that is accepted, in the vocabulary's own order.
    #[must_use]
    pub fn expected(&self) -> &[&'static str] {
        &self.expected
    }

    /// The accepted name `given` is nearest to, when exactly one is near
    /// enough to be a slip of the keyboard; `None` otherwise.
    ///
    /// Near means equal once case, `_`, `-` and spaces are set aside, or
    /// within one edit (an insertion, deletion, substitution or swap of two
    /// neighbors) for every three characters of the name, rounded up, so
    /// `"log"` and `"log2"` find `"log10"`. The
    /// distance is taken to the whole name and to each of its `_`-separated
    /// words of three letters or more, so `"mercator"` finds
    /// `"web_mercator"`. Two names equally near suggest neither.
    #[must_use]
    pub fn suggestion(&self) -> Option<&'static str> {
        self.suggestion
    }
}

impl std::fmt::Display for UnknownName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown {} {}", self.what, quoted(&self.given))?;
        if let Some(s) = self.suggestion {
            write!(f, "; did you mean {}?", quoted(s))?;
        }
        f.write_str(" (expected ")?;
        let n = self.expected.len();
        for (i, name) in self.expected.iter().enumerate() {
            let separator = match i {
                0 => "",
                _ if i + 1 == n && n == 2 => " or ",
                _ if i + 1 == n => ", or ",
                _ => ", ",
            };
            write!(f, "{separator}{}", quoted(name))?;
        }
        f.write_str(")")
    }
}

impl std::error::Error for UnknownName {}

/// `name` folded for comparison: lowercase, without `_`, `-` or spaces.
fn folded(name: &str) -> Vec<char> {
    name.chars()
        .filter(|c| !matches!(c, '_' | '-' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The one entry of `expected` nearest `given`, by the rule
/// [`UnknownName::suggestion`] states.
fn nearest(given: &str, expected: &[&'static str]) -> Option<&'static str> {
    let given = folded(given);
    if given.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &'static str)> = None;
    let mut tied = false;
    for &name in expected {
        let whole = std::iter::once(folded(name));
        let words = name
            .split('_')
            .filter(|w| w.chars().count() >= 3)
            .map(folded);
        let Some(d) = whole
            .chain(words)
            .filter_map(|candidate| {
                distance_within(&given, &candidate, candidate.len().div_ceil(3))
            })
            .min()
        else {
            continue;
        };
        match best {
            Some((b, _)) if d > b => {}
            Some((b, _)) if d == b => tied = true,
            _ => {
                best = Some((d, name));
                tied = false;
            }
        }
    }
    best.filter(|_| !tied).map(|(_, name)| name)
}

/// The optimal-string-alignment distance between `a` and `b` (insertions,
/// deletions, substitutions, and swaps of two neighbors), or `None` when it
/// is past `limit`.
///
/// The length difference is a floor on the distance, so a pair that differs
/// in length by more than `limit` is answered without the table: a long
/// string a caller sends costs nothing beyond folding it.
fn distance_within(a: &[char], b: &[char], limit: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    // Three rows of the table: two back, one back, and this one.
    let mut two_back: Vec<usize> = vec![0; b.len() + 1];
    let mut one_back: Vec<usize> = (0..=b.len()).collect();
    let mut row: Vec<usize> = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        row[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (one_back[j] + 1)
                .min(row[j - 1] + 1)
                .min(one_back[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(two_back[j - 2] + 1);
            }
            row[j] = d;
        }
        std::mem::swap(&mut two_back, &mut one_back);
        std::mem::swap(&mut one_back, &mut row);
    }
    let d = one_back[b.len()];
    (d <= limit).then_some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECTIONS: &[&str] = &[
        "source",
        "equirectangular",
        "web_mercator",
        "orthographic",
        "polar_stereographic",
        "mollweide",
        "robinson",
        "equal_earth",
    ];

    fn suggest(given: &str, expected: &[&'static str]) -> Option<&'static str> {
        UnknownName::new("name", given, expected).suggestion()
    }

    #[test]
    fn a_slip_is_answered_with_the_name_it_missed() {
        assert_eq!(suggest("lg10", &["linear", "log10"]), Some("log10"));
        assert_eq!(suggest("linaer", &["linear", "log10"]), Some("linear"));
        assert_eq!(
            suggest("bilinera", &["nearest", "bilinear"]),
            Some("bilinear")
        );
        assert_eq!(
            suggest("neerest", &["nearest", "bilinear"]),
            Some("nearest")
        );
        assert_eq!(suggest("molweide", PROJECTIONS), Some("mollweide"));
        assert_eq!(
            suggest("equirectangualr", PROJECTIONS),
            Some("equirectangular")
        );
    }

    #[test]
    fn case_and_separators_are_set_aside() {
        assert_eq!(suggest("Log10", &["linear", "log10"]), Some("log10"));
        assert_eq!(suggest("LOG10", &["linear", "log10"]), Some("log10"));
        assert_eq!(
            suggest("p-o-l-a-r", PROJECTIONS),
            Some("polar_stereographic")
        );
        assert_eq!(suggest("web-mercator", PROJECTIONS), Some("web_mercator"));
        assert_eq!(suggest("WebMercator", PROJECTIONS), Some("web_mercator"));
        assert_eq!(suggest("equal earth", PROJECTIONS), Some("equal_earth"));
    }

    #[test]
    fn a_word_of_a_name_finds_the_name() {
        assert_eq!(suggest("mercator", PROJECTIONS), Some("web_mercator"));
        assert_eq!(suggest("mercartor", PROJECTIONS), Some("web_mercator"));
        assert_eq!(suggest("polar", PROJECTIONS), Some("polar_stereographic"));
        // A word under three letters is not a name of its own.
        assert_eq!(suggest("up", &["north_up", "south_up"]), None);
        assert_eq!(suggest("up", &["north_up", "flipped"]), None);
    }

    #[test]
    fn a_name_far_from_every_entry_suggests_nothing() {
        assert_eq!(suggest("product", &["a_minus_b", "mean", "ratio"]), None);
        assert_eq!(suggest("lambert", PROJECTIONS), None);
        assert_eq!(suggest("", PROJECTIONS), None);
        // Nothing given is near nothing, even a one-letter name.
        assert_eq!(suggest("", &["x", "linear"]), None);
        assert_eq!(suggest("___", PROJECTIONS), None);
        // Two edits for a five-letter name; three is too many.
        assert_eq!(suggest("lgo", &["linear", "log10"]), None);
        assert_eq!(suggest("lgo1", &["linear", "log10"]), Some("log10"));
        // The allowance is the name's, rounded up: one for a three-letter word.
        assert_eq!(suggest("ln", &["linear", "log10"]), None);
    }

    #[test]
    fn a_short_or_cut_off_name_finds_the_longer_one() {
        assert_eq!(suggest("log", &["linear", "log10"]), Some("log10"));
        assert_eq!(suggest("log2", &["linear", "log10"]), Some("log10"));
        assert_eq!(suggest("robin", PROJECTIONS), Some("robinson"));
        assert_eq!(suggest("ortho", PROJECTIONS), None);
    }

    #[test]
    fn two_names_equally_near_suggest_neither() {
        // "pole" is a word of both.
        assert_eq!(suggest("pole", &["north_pole", "south_pole"]), None);
        assert_eq!(suggest("ab", &["ac", "ad"]), None);
        // A nearer name wins over one further away, whichever comes first.
        assert_eq!(suggest("ac", &["xx", "ab", "ac"]), Some("ac"));
        assert_eq!(suggest("abc", &["abd", "abc"]), Some("abc"));
    }

    #[test]
    fn the_distance_counts_each_kind_of_edit_once() {
        let d = |a: &str, b: &str| {
            let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
            distance_within(&a, &b, 10)
        };
        assert_eq!(d("abc", "abc"), Some(0));
        assert_eq!(d("abc", "abxc"), Some(1));
        assert_eq!(d("abc", "ac"), Some(1));
        assert_eq!(d("abc", "abx"), Some(1));
        assert_eq!(d("abc", "acb"), Some(1));
        assert_eq!(d("", "abc"), Some(3));
        assert_eq!(d("kitten", "sitting"), Some(3));
        // The limit is a ceiling, both by the table and by the length floor.
        let (a, b): (Vec<char>, Vec<char>) =
            ("kitten".chars().collect(), "sitting".chars().collect());
        assert_eq!(distance_within(&a, &b, 2), None);
        let long: Vec<char> = "x".repeat(1000).chars().collect();
        assert_eq!(distance_within(&long, &b, 2), None);
    }

    #[test]
    fn the_refusal_names_the_slip_and_the_list() {
        let e = UnknownName::new("scale mode", "lg10", &["linear", "log10"]);
        assert_eq!(
            e.to_string(),
            "unknown scale mode \"lg10\"; did you mean \"log10\"? (expected \"linear\" or \"log10\")"
        );
        let e = UnknownName::new(
            "projection",
            "lambert",
            &["source", "mollweide", "robinson"],
        );
        assert_eq!(
            e.to_string(),
            "unknown projection \"lambert\" (expected \"source\", \"mollweide\", or \"robinson\")"
        );
        let e = UnknownName::new("orientation", "x", &["north_up"]);
        assert_eq!(
            e.to_string(),
            "unknown orientation \"x\" (expected \"north_up\")"
        );
        assert_eq!(e.what(), "orientation");
        assert_eq!(e.given(), "x");
        assert_eq!(e.expected(), ["north_up"]);
    }

    #[test]
    fn a_long_name_costs_no_table() {
        let long = "y".repeat(1 << 20);
        let started = std::time::Instant::now();
        assert_eq!(suggest(&long, PROJECTIONS), None);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }
}
