//! Error types and helpers: [`FieldglassError`], plus [`printable_bytes`],
//! which turns raw bytes into readable text for an error message, and the
//! [`Rule`] and [`Reference`] a reader cites when it refuses or repairs input
//! (ADR-0022).
//!
//! Every reader in the workspace returns `FieldglassError`, so a program that
//! reads several formats handles one error type. Its variants split failures
//! into cases a host can act on differently:
//!
//! - [`InvalidMagic`](FieldglassError::InvalidMagic): the file doesn't start
//!   with the signature of the format it was opened as.
//! - [`Parse`](FieldglassError::Parse): the format is right, but a section
//!   didn't parse.
//! - [`UnsupportedSection`](FieldglassError::UnsupportedSection): the section
//!   parsed, but uses a template or packing this build doesn't decode.
//! - [`ShortRead`](FieldglassError::ShortRead): a source returned fewer bytes
//!   than it was asked for. This is a transfer problem, not a broken file, so
//!   a host can retry it.
//! - [`WrongLayout`](FieldglassError::WrongLayout),
//!   [`OutOfRange`](FieldglassError::OutOfRange) and
//!   [`Array`](FieldglassError::Array): the request didn't fit the file, such
//!   as an index past the end or a read too large to hold.
//! - [`Io`](FieldglassError::Io): reading from disk failed.
//! - [`NotFetched`](FieldglassError::NotFetched): a keyed source was never
//!   given objects the read needs. The keys are data, so a host fetches them
//!   and calls again.
//! - [`Located`](FieldglassError::Located): any of the above, with where in
//!   the file it happened. A reader adds a [`FieldglassErrorLocation`] at its section and
//!   message boundaries, and [`FieldglassError::kind`] looks past it.
//!
//! The enum is `#[non_exhaustive]`, so a new variant isn't a breaking change.
//! A `match` on it needs a wildcard arm.
//!
//! `printable_bytes` escapes anything unprintable, so a message about
//! unexpected bytes never puts raw binary into a log.

/// Everything the parsing and decode surface can fail with.
///
/// `#[non_exhaustive]` (#554) because four crates carrying this type are
/// published, so without it *every* new variant is a breaking change for a
/// downstream `match` — which is what has kept the structured variants this
/// enum still wants out of it. Adding one is now additive, and a consumer
/// matching on it needs a wildcard arm.
// No `Clone` and no `PartialEq` (#556), and the compiler settles it rather
// than taste: the `Io` variant holds a `std::io::Error`, which implements
// neither.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FieldglassError {
    /// Reading the file failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The bytes are the right format but a section did not parse.
    ///
    /// That includes a section that states something its format does not
    /// define: a value a code table reserves, or codes as missing where the
    /// decode needs it, or an indicator with nothing to point at. The file is
    /// damaged, as opposed to [`Self::UnsupportedSection`] (#1061).
    ///
    /// The long tail, deliberately (#554): a variant per message would be a
    /// hundred of them. A recurring *shape* earns a variant; a one-off does
    /// not.
    #[error("parse error: {0}")]
    Parse(String),
    /// The leading bytes are not the magic this reader expects.
    ///
    /// Built with [`Self::invalid_magic`], which renders `found` printably.
    #[error("invalid magic bytes: expected {expected}, found {found}")]
    InvalidMagic {
        /// The magic this reader requires, as it would be written.
        expected: &'static str,
        /// What was there instead, escaped for display.
        found: String,
    },
    /// The section parsed, but names a template or packing this build does not
    /// decode.
    ///
    /// Only for what the format defines: a value in a code table's range for
    /// local use counts, a reserved one is [`Self::Parse`] (#1061).
    ///
    /// Every reader returns it, for a filter, codec, compression or data type
    /// as well, so its text is `unsupported: …` and names no section; a GRIB
    /// reader's location names the section (#2057).
    #[error("unsupported: {0}")]
    UnsupportedSection(String),
    /// The call does not apply to the layout the reader opened — asking a
    /// classic NetCDF file for its NetCDF-4 / HDF5 metadata, say. Nothing
    /// failed to decode; the question was put to the wrong file, which is why
    /// this is not [`Self::Parse`]. A caller that matched on the layout first
    /// cannot produce it.
    #[error("not applicable to this file's layout: {0}")]
    WrongLayout(String),
    /// An index outside the collection it addresses.
    #[error("index {index} is outside the {bound} available")]
    OutOfRange {
        /// The index that was asked for.
        index: usize,
        /// How many there are, so the valid range is `0..bound`.
        bound: usize,
    },
    /// A source served fewer bytes than it was asked for.
    ///
    /// Its own variant, not [`Self::Parse`], because it is not a statement
    /// about the file: the bytes that arrived are fine as far as they go, and
    /// there are simply fewer of them than were requested. An in-memory buffer
    /// cannot produce this — [`ByteSource::read`](crate::bytes::ByteSource::read)
    /// bounds-checks against its own size — so it means a transport, and the
    /// right answer to a truncated transfer is to retry it. A corrupt file is
    /// to be reported. A host that saw both as `Parse` could not tell which it
    /// had (#707).
    #[error("the source served {got} of {wanted} bytes at {at}")]
    ShortRead {
        /// Offset in the source the read began at.
        at: u64,
        /// How many bytes came back.
        got: u64,
        /// How many were asked for.
        wanted: u64,
    },
    /// The array arithmetic refused something: a chunk-grid index or region,
    /// or a whole-variable read past [`MAX_VARIABLE_BYTES`](crate::MAX_VARIABLE_BYTES).
    ///
    /// Carried rather than flattened into a string so a reader that returns
    /// this type still hands back the numbers that failed: the axis and
    /// extent, or the element count and bytes.
    /// [`ArrayError`](crate::array::ArrayError) is its own type because
    /// callers keep it in enums deriving `Clone` and `PartialEq`, which this
    /// one cannot.
    #[error(transparent)]
    Array(#[from] crate::array::ArrayError),
    /// A keyed source was never given objects the read needs (#1171).
    ///
    /// Not the fill value and not a broken store: the host has not fetched
    /// them yet. The keys are data so a host can fetch exactly those and call
    /// again, rather than parse them out of prose. A key held only in part (a
    /// shard given by range) is named whole.
    ///
    /// Build one with [`FieldglassError::not_fetched`].
    #[error("{} not fetched: {}", count_keys(keys.len()), name_keys(keys))]
    #[non_exhaustive]
    NotFetched {
        /// The keys this read reached and the source was never given, in the
        /// order the read would have asked for them, each once. Once they are
        /// given, a retry may name more: a read that needs one object to find
        /// the next stops at the first it lacks.
        keys: Vec<String>,
    },
    /// Another error, with where in the file it happened (#1072).
    ///
    /// Its text is the error's, then the place: `parse error: … (at message
    /// 3, section 7, byte 1234)`. The error is in the text rather than the
    /// [`source`](std::error::Error::source), never both, so a caller that
    /// prints this with `{}` loses nothing. Built with [`FieldglassError::at`],
    /// which merges into an existing location rather than nesting a second
    /// one, so an error holds at most one of these and it is the outermost.
    /// Match on [`FieldglassError::kind`] to see past it.
    #[error("{error} (at {location})")]
    #[non_exhaustive]
    Located {
        /// Where the failure happened, as far as the reader knows.
        location: FieldglassErrorLocation,
        /// The failure.
        error: Box<FieldglassError>,
    },
}

/// The count half of a [`FieldglassError::NotFetched`] text.
fn count_keys(n: usize) -> String {
    if n == 1 {
        "1 key is".to_string()
    } else {
        format!("{n} keys are")
    }
}

/// The names half of a [`FieldglassError::NotFetched`] text: the first few
/// keys, since a read can owe thousands of chunks and the full list is data.
fn name_keys(keys: &[String]) -> String {
    const NAMED: usize = 4;
    let mut out: Vec<String> = keys.iter().take(NAMED).map(|k| quoted(k)).collect();
    if keys.len() > NAMED {
        out.push(format!("and {} more", keys.len() - NAMED));
    }
    out.join(", ")
}

/// Where an error happened, as far as the reader that raised it knows
/// (#1072).
///
/// Every field is optional because each format knows different things: a GRIB
/// reader knows the message, the section and its byte offset, and for a data
/// section the template it decodes; an array reader knows the variable. The
/// fields are the ones a host can act on or show. A validator's finding says
/// where it is with these fields too, and adds beside them how many bytes it
/// covers and the object it is about, which an error does not need
/// (ADR-0022).
///
/// `#[non_exhaustive]`, so build one with the constructors and setters below,
/// and a new field is not a breaking change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldglassErrorLocation {
    /// The message's index, counting from 0, within the bytes the reader was
    /// given. For a reader opened on one message, such as a GRIB reader's
    /// `from_message_at` or a GRIB2 `MessagePrefix`, that is that message,
    /// so 0, not its index in the file.
    ///
    /// A GRIB2 message that carries several fields (FM 92 regulation 92.1.3)
    /// is one entry per field, and this is the entry's index: the index a
    /// caller decodes it by. [`field_in_message`](Self::field_in_message)
    /// then says which field of its message that entry is.
    pub message_index: Option<usize>,
    /// Which field of a GRIB2 message that carries several, counting from 1
    /// as wgrib2's `N.k` does (#1840). `None` for a message of one field, and
    /// for every format that has no such thing.
    pub field_in_message: Option<u32>,
    /// Where the failing part starts, within the bytes the reader was given:
    /// the section's first byte when [`section`](Self::section) is known,
    /// else the message's. For a reader opened on one message it counts from
    /// that message's start, not the file's.
    pub byte_offset: Option<u64>,
    /// The section's number in its edition's own numbering: GRIB2 sections 0
    /// to 8, GRIB1 sections 0 to 5.
    pub section: Option<u8>,
    /// The template the section is decoded by, as WMO writes it: `5.51`.
    pub template: Option<String>,
    /// The variable or array, by its name in the file.
    pub variable: Option<String>,
}

impl FieldglassErrorLocation {
    /// A location in message `index`.
    #[must_use]
    pub fn message(index: usize) -> Self {
        Self {
            message_index: Some(index),
            ..Self::default()
        }
    }

    /// A location in the variable or array `name`.
    #[must_use]
    pub fn variable(name: impl Into<String>) -> Self {
        Self {
            variable: Some(name.into()),
            ..Self::default()
        }
    }

    /// Section `number`, starting at byte `offset`.
    #[must_use]
    pub fn section(number: u8, offset: u64) -> Self {
        Self {
            section: Some(number),
            byte_offset: Some(offset),
            ..Self::default()
        }
    }

    /// This location, starting at byte `offset`.
    #[must_use]
    pub fn at_offset(mut self, offset: u64) -> Self {
        self.byte_offset = Some(offset);
        self
    }

    /// This location, in message `index`.
    #[must_use]
    pub fn in_message(mut self, index: usize) -> Self {
        self.message_index = Some(index);
        self
    }

    /// This location, in field `field` of its message, counting from 1.
    #[must_use]
    pub fn in_field(mut self, field: u32) -> Self {
        self.field_in_message = Some(field);
        self
    }

    /// This location, decoded by template `section.number`.
    #[must_use]
    pub fn with_template(mut self, section: u8, number: u16) -> Self {
        self.template = Some(format!("{section}.{number}"));
        self
    }

    /// Whether nothing is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Fill each field this location does not know from `outer`.
    ///
    /// The inner location is the more specific one: a section's offset wins
    /// over its message's.
    pub fn fill_from(&mut self, outer: &FieldglassErrorLocation) {
        let FieldglassErrorLocation {
            message_index,
            field_in_message,
            byte_offset,
            section,
            template,
            variable,
        } = outer;
        self.message_index = self.message_index.or(*message_index);
        self.field_in_message = self.field_in_message.or(*field_in_message);
        self.byte_offset = self.byte_offset.or(*byte_offset);
        self.section = self.section.or(*section);
        if self.template.is_none() {
            self.template.clone_from(template);
        }
        if self.variable.is_none() {
            self.variable.clone_from(variable);
        }
    }
}

impl std::fmt::Display for FieldglassErrorLocation {
    /// `message 3, section 7, template 5.0, byte 1234`, naming only what is
    /// known, or `an unknown place` when nothing is.
    ///
    /// For a field of a message that carries several, the index counts
    /// fields, not messages, so it is named an entry and the field is said
    /// beside it: `entry 3 (field 2 of its message), section 7, …` (#1840).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut parts = Vec::new();
        if let Some(v) = &self.variable {
            parts.push(format!("variable {}", quoted(v)));
        }
        match (self.message_index, self.field_in_message) {
            (Some(i), Some(k)) => parts.push(format!("entry {i} (field {k} of its message)")),
            (Some(i), None) => parts.push(format!("message {i}")),
            (None, Some(k)) => parts.push(format!("field {k} of its message")),
            (None, None) => {}
        }
        if let Some(s) = self.section {
            parts.push(format!("section {s}"));
        }
        if let Some(t) = &self.template {
            parts.push(format!("template {t}"));
        }
        if let Some(o) = self.byte_offset {
            parts.push(format!("byte {o}"));
        }
        if parts.is_empty() {
            f.write_str("an unknown place")
        } else {
            f.write_str(&parts.join(", "))
        }
    }
}

impl FieldglassError {
    /// An [`InvalidMagic`](Self::InvalidMagic) naming what was expected and
    /// what the bytes held.
    ///
    /// A constructor rather than a struct literal at each call site so the
    /// rendering of `found` happens once: a reader that built the string itself
    /// would be free to print raw bytes, which is the thing
    /// [`printable_bytes`] exists to prevent. Pass the bytes at the position
    /// the magic was expected; only the leading few are kept, since a magic is
    /// never long and the rest is unbounded attacker data.
    #[must_use]
    pub fn invalid_magic(expected: &'static str, found: &[u8]) -> Self {
        const KEPT: usize = 8;
        Self::InvalidMagic {
            expected,
            found: printable_bytes(&found[..found.len().min(KEPT)]),
        }
    }

    /// An [`OutOfRange`](Self::OutOfRange) for `index` against a collection of
    /// `bound` items.
    #[must_use]
    pub fn out_of_range(index: usize, bound: usize) -> Self {
        Self::OutOfRange { index, bound }
    }

    /// [`NotFetched`](Self::NotFetched) for `keys`.
    #[must_use]
    pub fn not_fetched(keys: Vec<String>) -> Self {
        Self::NotFetched { keys }
    }

    /// This error, at `location`.
    ///
    /// An error that already has a location keeps what it knows and takes
    /// only the fields it lacks from `location`, so a reader can add the
    /// section and its caller the message without nesting. An empty location
    /// changes nothing.
    #[must_use]
    pub fn at(self, location: FieldglassErrorLocation) -> Self {
        match self {
            Self::Located {
                location: mut inner,
                error,
            } => {
                inner.fill_from(&location);
                Self::Located {
                    location: inner,
                    error,
                }
            }
            other if location.is_empty() => other,
            other => Self::Located {
                location,
                error: Box::new(other),
            },
        }
    }

    /// Where this error happened, if a reader said.
    #[must_use]
    pub fn location(&self) -> Option<&FieldglassErrorLocation> {
        match self {
            Self::Located { location, .. } => Some(location),
            _ => None,
        }
    }

    /// The error itself, past any [`Located`](Self::Located) wrapper: what
    /// to `match` on.
    #[must_use]
    pub fn kind(&self) -> &Self {
        match self {
            Self::Located { error, .. } => error.kind(),
            other => other,
        }
    }

    /// The location (empty if none) and the error itself, taken apart.
    #[must_use]
    pub fn into_parts(self) -> (FieldglassErrorLocation, Self) {
        match self {
            Self::Located { location, error } => {
                let (mut inner, kind) = error.into_parts();
                inner.fill_from(&location);
                (inner, kind)
            }
            other => (FieldglassErrorLocation::default(), other),
        }
    }
}

/// Render bytes for an error message, escaping anything unprintable.
///
/// The "found" half of a magic mismatch is arbitrary binary — a stale offset
/// lands in packed data — and printing it raw would put control characters into
/// a host's log or a test's assertion output. Public because
/// `fieldglass-fetchplan` reports the same mismatch about a fetched message and
/// had its own copy of this; one implementation means the two cannot render the
/// same bytes differently.
#[must_use]
pub fn printable_bytes(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                (b as char).to_string()
            } else {
                format!("\\x{b:02x}")
            }
        })
        .collect()
}

/// Quote a name from a file or a request for an error message: wrapped in
/// `"`, with only what would break the quoting or hide in it escaped.
///
/// Rust's `{:?}` is not that: it also escapes every combining mark, so
/// `temperature` typed with a decomposed `e` and an acute accent (what a Zarr
/// directory made on a macOS HFS+ volume holds) reads back as
/// `"tempe\u{301}rature"`, while the variables list shows it as typed. This
/// writes text as it was typed, except for:
///
/// - `"` and `\`, escaped with a backslash, so the quoted text ends where the
///   name ends;
/// - the control characters (Unicode category Cc), as `\n`, `\r`, `\t`, `\0`
///   or `\u{..}`;
/// - the format characters (category Cf: the zero-width space and joiners,
///   the bidirectional marks, the byte order mark, the soft hyphen), the line
///   and paragraph separators (U+2028, U+2029), the Hangul fillers (U+115F,
///   U+1160, U+3164, U+FFA0) and the combining grapheme joiner (U+034F), as
///   `\u{..}`. These draw nothing, so a refusal that names one would
///   otherwise look like it quoted a name identical to the one beside it;
/// - a combining (grapheme-extending) mark that begins the name, as
///   `\u{..}`, because written there it would draw on the opening quote.
///   The test is Rust's own, so a character it cannot print is escaped there
///   too, unless it is a space or a private-use character.
///
/// Everything else passes through unchanged: combining marks after a
/// character, composed or decomposed letters, emoji and their variation
/// selectors, and every other character. Other invisible characters, such as
/// the space characters, are not escaped. The text is wording for a message,
/// not a format to parse back.
#[must_use]
pub fn quoted(name: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(name.len() + 2);
    out.push('"');
    for (at, c) in name.chars().enumerate() {
        match c {
            // `escape_debug` escapes the grapheme-extending (combining) marks,
            // and also the characters it cannot print. Of those, a space or
            // a private-use character is kept as typed; what is left at the
            // start is a mark that would attach to the opening quote.
            c if at == 0
                && c.escape_debug().to_string().starts_with("\\u{")
                && !c.is_whitespace()
                && !is_private_use(c) =>
            {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() || is_invisible_format(c) => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A private-use character: the writer's own, drawn as the font draws it.
fn is_private_use(c: char) -> bool {
    matches!(u32::from(c), 0xE000..=0xF8FF | 0xF_0000..=0xF_FFFD | 0x10_0000..=0x10_FFFD)
}

/// A character that draws nothing and is not a control character: Unicode
/// category Cf, plus the line and paragraph separators (Zl, Zp). The standard
/// library has no test for the category, and a table crate would add a
/// dependency to every format reader, so the ranges are listed here (Unicode
/// 16; the category is stable and new members are rare).
fn is_invisible_format(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x034F
            | 0x115F..=0x1160
            | 0x3164
            | 0xFFA0
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// A rule of a file format that a reader checks, with the documents it comes
/// from (ADR-0022).
///
/// A reader declares each rule once, as a `static`, beside the code that
/// checks it, and a finding that code reports names it. That is what keeps a
/// validator's findings and the decoder's behavior one thing: the rule a
/// finding cites is the rule the decoder enforced, not a second copy of it.
///
/// `#[non_exhaustive]`, so build one with [`Rule::new`].
#[derive(Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Rule {
    id: &'static str,
    title: &'static str,
    references: &'static [Reference],
}

impl Rule {
    /// A rule called `id`, stated as `title`, citing `references`.
    ///
    /// `id` is the rule's stable name: lowercase, dot-separated, starting
    /// with the format (`tiff.ifd.chain`). Once published, an id keeps its
    /// meaning; a rule that splits gets new ids. `title` is the rule in one
    /// sentence, as a host shows it beside a finding.
    #[must_use]
    pub const fn new(
        id: &'static str,
        title: &'static str,
        references: &'static [Reference],
    ) -> Self {
        Self {
            id,
            title,
            references,
        }
    }

    /// The rule's stable name.
    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.id
    }

    /// The rule in one sentence.
    #[must_use]
    pub const fn title(&self) -> &'static str {
        self.title
    }

    /// Where the rule is written down: a specification's section or table,
    /// or for a rule a reference tool sets, that tool's documentation.
    #[must_use]
    pub const fn references(&self) -> &'static [Reference] {
        self.references
    }
}

/// One document a [`Rule`] cites: which part, which edition, and a link to it.
///
/// `#[non_exhaustive]`, so build one with [`Reference::new`].
#[derive(Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Reference {
    label: &'static str,
    edition: &'static str,
    url: &'static str,
}

impl Reference {
    /// The part of a document called `label`, in `edition`, found at `url`.
    ///
    /// `label` names the document and its section or table ("TIFF 6.0
    /// Section 2, Image File Directory"), so the citation still reads when a
    /// link can only reach the document. `edition` is the version cited, and
    /// `url` opens that edition, as deep into it as the source allows.
    #[must_use]
    pub const fn new(label: &'static str, edition: &'static str, url: &'static str) -> Self {
        Self {
            label,
            edition,
            url,
        }
    }

    /// The document and the section or table.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        self.label
    }

    /// The edition or version cited.
    #[must_use]
    pub const fn edition(&self) -> &'static str {
        self.edition
    }

    /// A link to that edition's section or table.
    #[must_use]
    pub const fn url(&self) -> &'static str {
        self.url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_writes_a_decomposed_name_as_typed() {
        // `e` then U+0301, as HFS+ stores it: `{:?}` writes `\u{301}`.
        assert_eq!(quoted("tempe\u{301}rature"), "\"tempe\u{301}rature\"");
        assert_eq!(quoted("temp\u{e9}rature"), "\"temp\u{e9}rature\"");
        assert_eq!(
            quoted("\u{6e29}\u{5ea6} \u{1f321}"),
            "\"\u{6e29}\u{5ea6} \u{1f321}\""
        );
    }

    #[test]
    fn quoted_escapes_what_breaks_or_hides_in_the_quotes() {
        assert_eq!(quoted(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(quoted("a\nb\t\r\0"), r#""a\nb\t\r\0""#);
        assert_eq!(quoted("\u{1b}\u{7f}\u{85}"), r#""\u{1b}\u{7f}\u{85}""#);
        // The invisible format characters are made visible: zero-width
        // space, joiner, byte order mark, right-to-left override, soft
        // hyphen and line separator.
        assert_eq!(quoted("a\u{200b}b"), r#""a\u{200b}b""#);
        assert_eq!(
            quoted("\u{200d}\u{feff}\u{202e}\u{ad}\u{2028}"),
            r#""\u{200d}\u{feff}\u{202e}\u{ad}\u{2028}""#
        );
        assert_eq!(quoted(""), "\"\"");
        // The fillers and the combining grapheme joiner draw nothing either.
        assert_eq!(
            quoted("a\u{115f}\u{1160}\u{3164}\u{ffa0}\u{34f}b"),
            r#""a\u{115f}\u{1160}\u{3164}\u{ffa0}\u{34f}b""#
        );
        // An emoji keeps its variation selector.
        assert_eq!(quoted("\u{2764}\u{fe0f}"), "\"\u{2764}\u{fe0f}\"");
    }

    #[test]
    fn quoted_escapes_a_combining_mark_only_at_the_start() {
        assert_eq!(quoted("\u{301}x"), r#""\u{301}x""#);
        assert_eq!(quoted("x\u{301}"), "\"x\u{301}\"");
        assert_eq!(quoted("\u{20d0}"), r#""\u{20d0}""#);
        // A space or a private-use character at the start is not a mark.
        assert_eq!(quoted("\u{a0}x"), "\"\u{a0}x\"");
        assert_eq!(quoted("\u{e000}x"), "\"\u{e000}x\"");
    }

    #[test]
    fn printable_bytes_escapes_the_unprintable_and_keeps_the_rest() {
        assert_eq!(printable_bytes(b"GRIB"), "GRIB");
        assert_eq!(printable_bytes(&[0x00, 0x1f, 0x7f]), "\\x00\\x1f\\x7f");
        // A space is kept: it is what separates fields in the formats that
        // have text headers, so escaping it would make the output harder to
        // read rather than safer.
        assert_eq!(printable_bytes(b"a b"), "a b");
    }

    #[test]
    fn invalid_magic_keeps_only_the_leading_bytes() {
        // The buffer is attacker-sized; the message must not be.
        let err = FieldglassError::invalid_magic("GRIB", &[b'X'; 4096]);
        let FieldglassError::InvalidMagic { expected, found } = &err else {
            panic!("expected InvalidMagic, got {err:?}");
        };
        assert_eq!(*expected, "GRIB");
        assert_eq!(found, "XXXXXXXX", "eight bytes kept, not four thousand");
    }

    #[test]
    fn invalid_magic_takes_a_buffer_shorter_than_the_window() {
        // The slice is `..min(len, KEPT)`, so a two-byte buffer must not panic.
        let err = FieldglassError::invalid_magic("CDF", b"\x89H");
        assert_eq!(
            err.to_string(),
            "invalid magic bytes: expected CDF, found \\x89H"
        );
    }

    #[test]
    fn a_location_merges_rather_than_nesting() {
        let err = FieldglassError::Parse("bad bitmap".into())
            .at(FieldglassErrorLocation::section(6, 120))
            .at(FieldglassErrorLocation::message(3).at_offset(100));
        let FieldglassError::Located { location, error } = &err else {
            panic!("expected Located, got {err:?}");
        };
        // The section's offset wins over the message's; the message index is
        // filled in from outside.
        assert_eq!(location.byte_offset, Some(120));
        assert_eq!(location.section, Some(6));
        assert_eq!(location.message_index, Some(3));
        assert!(
            matches!(**error, FieldglassError::Parse(_)),
            "one layer only"
        );
        assert!(matches!(err.kind(), FieldglassError::Parse(_)));
        assert_eq!(
            err.to_string(),
            "parse error: bad bitmap (at message 3, section 6, byte 120)"
        );
        assert!(
            std::error::Error::source(&err).is_none(),
            "the failure is in the text, so it is not the source as well"
        );
    }

    /// Every reader returns this variant, and only GRIB and BUFR have
    /// sections, so its text names none (#2057): a NetCDF, Zarr or TIFF
    /// refusal read `unsupported section: …`.
    #[test]
    fn an_unsupported_refusal_names_no_section() {
        let err = FieldglassError::UnsupportedSection("Zarr dtype \"<f2\"".into());
        assert_eq!(err.to_string(), "unsupported: Zarr dtype \"<f2\"");
    }

    #[test]
    fn an_empty_location_changes_nothing() {
        let err = FieldglassError::Parse("x".into()).at(FieldglassErrorLocation::default());
        assert!(matches!(err, FieldglassError::Parse(_)));
        assert!(err.location().is_none());
    }

    #[test]
    fn not_fetched_names_a_few_keys_and_keeps_them_all() {
        let keys: Vec<String> = (0..6).map(|i| format!("t/0.{i}")).collect();
        let err = FieldglassError::NotFetched { keys: keys.clone() };
        assert_eq!(
            err.to_string(),
            "6 keys are not fetched: \"t/0.0\", \"t/0.1\", \"t/0.2\", \"t/0.3\", and 2 more"
        );
        let one = FieldglassError::NotFetched {
            keys: vec!["t/.zattrs".into()],
        };
        assert_eq!(one.to_string(), "1 key is not fetched: \"t/.zattrs\"");
    }

    #[test]
    fn out_of_range_states_the_index_and_the_bound() {
        let err = FieldglassError::out_of_range(7, 3);
        assert_eq!(err.to_string(), "index 7 is outside the 3 available");
    }
}
