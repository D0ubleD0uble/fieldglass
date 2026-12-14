//! What a reader found wrong in a file, the rule it broke, and what it did
//! about it (ADR-0022, #2003).
//!
//! A [`Finding`] is one such thing, as plain data a host shows or a program
//! reads. Its [`Rule`] is the rule the reader enforced, declared once beside
//! the check as a [`fieldglass_core::Rule`], with the documents it comes from.
//! [`Session::findings`](crate::Session::findings) returns a file's findings,
//! and [`rules`] every rule this build's readers can cite.
//!
//! A refusal is the same thing seen as an error: a reader that refuses a
//! message or a file has found a `fatal` finding and stopped there. ADR-0022
//! says how the two meet.

use crate::error::ErrorLocation;

/// How bad a [`Finding`] is.
///
/// A finding built by [`Finding::new`] takes it from what the reader did
/// ([`ReaderAction::severity`]), so the two agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Severity {
    /// The reader refused what the finding is about: the file, a message, an
    /// array. Nothing of it was read.
    Fatal,
    /// The input was wrong and the reader read it anyway, by changing or
    /// leaving out part of it. What was read is not exactly what the file
    /// says.
    Repaired,
    /// The input breaks no rule the reader enforces but is unusual enough to
    /// say, and was read as written.
    Suspicious,
}

/// What the reader did about a [`Finding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ReaderAction {
    /// Refused it, with an error.
    Refused,
    /// Read it with a value it worked out in place of the one the file has,
    /// which [`Finding::used`] names when the reader knows it.
    Repaired,
    /// Read past it: a value, a tag or the rest of a chain left out.
    Ignored,
    /// Read it as written.
    ReadAsWritten,
}

impl ReaderAction {
    /// How bad a finding is when the reader did this: `fatal` for a refusal,
    /// `repaired` for a repair or something left out, `suspicious` for input
    /// read as written.
    #[must_use]
    pub fn severity(self) -> Severity {
        match self {
            Self::Refused => Severity::Fatal,
            Self::Repaired | Self::Ignored => Severity::Repaired,
            Self::ReadAsWritten => Severity::Suspicious,
        }
    }
}

/// One document a [`Rule`] cites: which part, which edition, and a link to it.
///
/// The wire form of [`fieldglass_core::Reference`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Reference {
    /// The document and its section or table, such as "TIFF 6.0 Section 2,
    /// Image File Directory".
    label: String,
    /// The edition or version cited.
    edition: String,
    /// A link to that edition's section or table, as deep as the source
    /// allows.
    url: String,
}

impl Reference {
    /// The document and its section or table.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The edition or version cited.
    #[must_use]
    pub fn edition(&self) -> &str {
        &self.edition
    }

    /// A link to that edition's section or table.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl From<&fieldglass_core::Reference> for Reference {
    fn from(r: &fieldglass_core::Reference) -> Self {
        Self {
            label: r.label().to_string(),
            edition: r.edition().to_string(),
            url: r.url().to_string(),
        }
    }
}

/// A rule of a file format, with the documents it comes from.
///
/// The wire form of [`fieldglass_core::Rule`]. Every finding of one rule
/// carries the same rule, so a host can group findings by
/// [`id`](Self::id) and show the references once.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Rule {
    /// The rule's stable name, lowercase and dot-separated, starting with the
    /// format: `tiff.ifd.chain`. An id keeps its meaning once published.
    id: String,
    /// The rule in one sentence.
    title: String,
    /// Where the rule is written down. Every rule in [`rules`] cites at
    /// least one document.
    references: Vec<Reference>,
}

impl Rule {
    /// The rule's stable name.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The rule in one sentence.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Where the rule is written down.
    #[must_use]
    pub fn references(&self) -> &[Reference] {
        &self.references
    }
}

impl From<&fieldglass_core::Rule> for Rule {
    fn from(r: &fieldglass_core::Rule) -> Self {
        Self {
            id: r.id().to_string(),
            title: r.title().to_string(),
            references: r.references().iter().map(Reference::from).collect(),
        }
    }
}

/// Something a reader found wrong in a file: the rule, where, how bad, and
/// what the reader did about it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Finding {
    /// The rule the file broke.
    rule: Rule,
    /// How bad it is: what [`action`](Self::action) implies.
    severity: Severity,
    /// What the reader did.
    action: ReaderAction,
    /// Where it is, in the terms an error gives a place.
    location: ErrorLocation,
    /// How many bytes, from the location's `byteOffset`, the finding covers.
    /// `null` when the reader does not know.
    byte_length: Option<u64>,
    /// What within the location the finding is about, in the format's own
    /// terms: a TIFF tag (`tag 317`), a store key, an object's path. `null`
    /// when the location says it all.
    object: Option<String>,
    /// The value the file has, as text. `null` when there is no one value to
    /// show.
    found: Option<String>,
    /// What the rule allows there, as text. `null` when there is no one value
    /// to show.
    expected: Option<String>,
    /// What the reader read in place of [`found`](Self::found) when it
    /// repaired. `null` otherwise, and when it does not know.
    used: Option<String>,
    /// What was wrong, in words.
    message: String,
}

impl Finding {
    /// A finding of `rule` at `location`, where the reader did `action`,
    /// described by `message`. Its severity is `action`'s.
    ///
    /// The rule is one a reader declared, which is what keeps a finding's
    /// rule the rule the reader enforced.
    #[must_use]
    pub fn new(
        rule: &fieldglass_core::Rule,
        action: ReaderAction,
        location: ErrorLocation,
        message: impl Into<String>,
    ) -> Self {
        Self {
            rule: Rule::from(rule),
            severity: action.severity(),
            action,
            location,
            byte_length: None,
            object: None,
            found: None,
            expected: None,
            used: None,
            message: message.into(),
        }
    }

    /// This finding, covering `length` bytes from its location's offset.
    #[must_use]
    pub fn with_byte_length(mut self, length: u64) -> Self {
        self.byte_length = Some(length);
        self
    }

    /// This finding, about `object` within its location.
    #[must_use]
    pub fn with_object(mut self, object: impl Into<String>) -> Self {
        self.object = Some(object.into());
        self
    }

    /// This finding, with the value the file has.
    #[must_use]
    pub fn with_found(mut self, found: impl Into<String>) -> Self {
        self.found = Some(found.into());
        self
    }

    /// This finding, with what the rule allows.
    #[must_use]
    pub fn with_expected(mut self, expected: impl Into<String>) -> Self {
        self.expected = Some(expected.into());
        self
    }

    /// This finding, with what the reader read in place of the file's value.
    #[must_use]
    pub fn with_used(mut self, used: impl Into<String>) -> Self {
        self.used = Some(used.into());
        self
    }

    /// The rule the file broke.
    #[must_use]
    pub fn rule(&self) -> &Rule {
        &self.rule
    }

    /// How bad it is.
    #[must_use]
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// What the reader did.
    #[must_use]
    pub fn action(&self) -> ReaderAction {
        self.action
    }

    /// Where it is.
    #[must_use]
    pub fn location(&self) -> &ErrorLocation {
        &self.location
    }

    /// How many bytes from the location's offset it covers, when known.
    #[must_use]
    pub fn byte_length(&self) -> Option<u64> {
        self.byte_length
    }

    /// What within the location it is about, when the location does not say.
    #[must_use]
    pub fn object(&self) -> Option<&str> {
        self.object.as_deref()
    }

    /// The value the file has, when there is one to show.
    #[must_use]
    pub fn found(&self) -> Option<&str> {
        self.found.as_deref()
    }

    /// What the rule allows, when there is one value to show.
    #[must_use]
    pub fn expected(&self) -> Option<&str> {
        self.expected.as_deref()
    }

    /// What the reader read in place of the file's value, when it repaired
    /// and knows.
    #[must_use]
    pub fn used(&self) -> Option<&str> {
        self.used.as_deref()
    }

    /// What was wrong, in words.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Every rule this build's readers can cite in a [`Finding`], by
/// [`id`](Rule::id), each once.
///
/// The rule table ADR-0022 calls for: what a host lists beside the findings,
/// and what `crates/fieldglass/schema/rules.json` records so the references'
/// links can be checked without building this crate. A format whose reader
/// reports no findings yet has no rules here.
#[must_use]
pub fn rules() -> Vec<Rule> {
    let groups: &[&[&fieldglass_core::Rule]] = &[
        #[cfg(feature = "geotiff")]
        fieldglass_geotiff::RULES,
    ];
    let mut out: Vec<Rule> = groups
        .iter()
        .flat_map(|g| g.iter())
        .map(|r| Rule::from(*r))
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// The finding a GeoTIFF reader's [`Problem`](fieldglass_geotiff::Problem)
/// is: the rule its action cites, the IFD as its location, and the tag as
/// its object.
///
/// A tag ignored and a chain ended are something left out; a byte count
/// computed and a tag read as GDAL reads it are repairs. An action this
/// crate does not know yet is a repair too: every problem is input the
/// reader read anyway, so its severity is `repaired` whichever it is.
#[cfg(feature = "geotiff")]
pub(crate) fn from_tiff_problem(problem: &fieldglass_geotiff::Problem) -> Finding {
    use fieldglass_geotiff::Action;
    let action = match problem.action() {
        Action::TagIgnored | Action::ChainEnded => ReaderAction::Ignored,
        _ => ReaderAction::Repaired,
    };
    let finding = Finding::new(
        problem.rule(),
        action,
        ErrorLocation::from(problem.location()),
        problem.message(),
    );
    match problem.tag() {
        Some(tag) => finding.with_object(format!("tag {tag}")),
        None => finding,
    }
}
