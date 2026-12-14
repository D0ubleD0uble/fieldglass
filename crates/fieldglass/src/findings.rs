//! What a reader found wrong in a file, the rule it broke, and what it did
//! about it (ADR-0022, #2003).
//!
//! A [`Finding`] is one such thing, as plain data a host shows or a program
//! reads. It names its rule by [`id`](Rule::id); [`rules`] is the table of
//! every rule this build's readers can cite, with the documents each comes
//! from, which a host looks the id up in. A rule is declared once beside the
//! check that enforces it, as a [`fieldglass_core::Rule`].
//! [`Session::findings`](crate::Session::findings) returns a file's findings.
//!
//! What the reader did is `core`'s [`ReaderAction`](crate::ReaderAction), and
//! how bad that is its [`Severity`](crate::Severity), so every reader
//! classifies its own actions with an exhaustive match and none is guessed
//! here.
//!
//! A refusal is the same thing seen as an error: a reader that refuses a
//! message or a file has found a `fatal` finding and stopped there. ADR-0022
//! says how the two meet.

use crate::error::ErrorLocation;
use crate::{ReaderAction, Severity};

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
/// The wire form of [`fieldglass_core::Rule`]. A [`Finding`] names its rule
/// by [`id`](Self::id), and [`rules`] lists each rule once, so the title and
/// references cross once however many findings cite them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Rule {
    /// The rule's stable name, lowercase and dot-separated, starting with the
    /// format: `tiff.ifd.chain`. A limit of a reader's own, not a rule of the
    /// format, starts with `fieldglass.`. An id keeps its meaning once
    /// published.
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
///
/// The wire form of [`fieldglass_core::Finding`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct Finding {
    /// The [`id`](Rule::id) of the rule the file broke. Look it up in
    /// [`rules`] for its title and references.
    rule: String,
    /// How bad it is. A finding [`Session::findings`](crate::Session::findings)
    /// returns has the severity its [`action`](Self::action) implies
    /// ([`ReaderAction::severity`]).
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::vocabulary::severity")
    )]
    severity: Severity,
    /// What the reader did.
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::vocabulary::reader_action")
    )]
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
    /// How many more findings of this rule the reader found in the file and
    /// did not list, past the most it lists of one rule. 0 but on the last
    /// finding listed of a rule that had more.
    unlisted: u64,
    /// What was wrong, in words.
    message: String,
}

impl From<&fieldglass_core::Finding> for Finding {
    fn from(f: &fieldglass_core::Finding) -> Self {
        Self {
            rule: f.rule().id().to_string(),
            severity: f.severity(),
            action: f.action(),
            location: ErrorLocation::from(f.location().clone()),
            byte_length: f.byte_length(),
            object: f.object().map(str::to_string),
            found: f.found().map(str::to_string),
            expected: f.expected().map(str::to_string),
            used: f.used().map(str::to_string),
            unlisted: f.unlisted(),
            message: f.message().to_string(),
        }
    }
}

impl Finding {
    /// The [`id`](Rule::id) of the rule the file broke.
    #[must_use]
    pub fn rule(&self) -> &str {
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

    /// How many more findings of this rule were found and not listed.
    #[must_use]
    pub fn unlisted(&self) -> u64 {
        self.unlisted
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
/// The rule table ADR-0022 calls for: where a host looks up a finding's
/// rule, and what `crates/fieldglass/schema/rules.json` records so the
/// references' links can be checked without building this crate. A format
/// whose reader reports no findings yet has no rules here.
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
