//! GDAL's per-band metadata in the `GDAL_METADATA` tag (42112), read as GDAL
//! 3.12 reads it (`GTiffDataset::LoadMetadata`, #1980).
//!
//! The tag holds a small XML document:
//!
//! ```text
//! <GDALMetadata>
//!   <Item name="SCALE" sample="0" role="scale">0.01</Item>
//!   <Item name="OFFSET" sample="0" role="offset">273.15</Item>
//!   <Item name="UNITTYPE" sample="0" role="unittype">K</Item>
//!   <Item name="DESCRIPTION" sample="0" role="description">air temperature</Item>
//! </GDALMetadata>
//! ```
//!
//! An `Item` whose `sample` is a band, counted from 0, and whose `role` is
//! `scale`, `offset`, `unittype` or `description` sets that band's value.
//! Everything else in the tag (dataset metadata, other roles, other domains)
//! is not read here; it stays in [`Ifd::gdal_metadata`](crate::Ifd::gdal_metadata).
//!
//! GDAL's rules, followed here: names compare without regard to case; an
//! item's value is its text only when the text is its one child; `sample`
//! is read as C's `atoi` reads it (so text that isn't a number is band 0)
//! and an item past the last band is skipped; a number is read as
//! `CPLAtofM` reads it, the longest number at the front of the text; a
//! later item for the same band and role wins. GDAL decodes the XML escapes
//! twice, once parsing and once more on the value, and so does this. A tag
//! that isn't well-formed XML is ignored whole, as GDAL ignores it, and
//! listed among the file's problems.
//!
//! No XML crate: this is a reader for the one shape GDAL writes, a few
//! hundred lines with no recursion, so a deep or long document costs memory
//! in proportion to its size and nothing more.

use crate::decode::nodata_f64;

/// What GDAL's `GDAL_METADATA` tag says about one band: its scale, offset,
/// units and description. See [`Ifd::band_metadata`](crate::Ifd::band_metadata).
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct BandMetadata {
    scale: Option<f64>,
    offset: Option<f64>,
    units: Option<String>,
    description: Option<String>,
}

impl BandMetadata {
    /// The scale a stored value is multiplied by, when the tag states one
    /// (role `scale`). GDAL reads a band without one as 1.
    #[must_use]
    pub fn scale(&self) -> Option<f64> {
        self.scale
    }

    /// The offset added after scaling, when the tag states one (role
    /// `offset`). GDAL reads a band without one as 0.
    #[must_use]
    pub fn offset(&self) -> Option<f64> {
        self.offset
    }

    /// The units, as written (role `unittype`), which may be empty.
    #[must_use]
    pub fn units(&self) -> Option<&str> {
        self.units.as_deref()
    }

    /// The band's description, as written (role `description`).
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// Whether the tag says nothing about the band.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// One step through the document.
#[derive(Debug, PartialEq)]
enum Event {
    /// An element's start, with its attributes (names as written, values
    /// unescaped once), and whether it closes itself.
    Start {
        name: String,
        attributes: Vec<(String, String)>,
        empty: bool,
    },
    /// An element's end.
    End,
    /// Text, unescaped once. Text that is only whitespace is not an event,
    /// as GDAL's parser keeps none between elements.
    Text(String),
}

/// The XML escapes: the five named ones and numeric character references.
/// An `&` that starts none of them is kept as it is.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.find(';').filter(|&end| end <= 12).and_then(|end| {
            let entity = &rest[1..end];
            let c = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .map(|hex| u32::from_str_radix(hex, 16))
                    .or_else(|| entity.strip_prefix('#').map(str::parse::<u32>))
                    .and_then(Result::ok)
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether `c` may be in an element or attribute name.
fn name_char(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '<' | '>' | '/' | '=' | '"' | '\'' | '?' | '!')
}

/// The document as events, its tags checked to match, or why it is not
/// well-formed.
fn events(text: &str) -> Result<Vec<Event>, String> {
    let mut out = Vec::new();
    let mut open: Vec<String> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            push_text(&mut out, rest, &open)?;
            break;
        };
        push_text(&mut out, &rest[..at], &open)?;
        rest = &rest[at..];
        if let Some(body) = rest.strip_prefix("<!--") {
            let end = body.find("-->").ok_or("a comment is not closed")?;
            rest = &body[end + 3..];
        } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let end = body.find("]]>").ok_or("a CDATA section is not closed")?;
            if open.is_empty() {
                return Err("text outside the root element".into());
            }
            out.push(Event::Text(body[..end].to_owned()));
            rest = &body[end + 3..];
        } else if let Some(body) = rest.strip_prefix("<?") {
            let end = body
                .find("?>")
                .ok_or("a processing instruction is not closed")?;
            rest = &body[end + 2..];
        } else if let Some(body) = rest.strip_prefix("<!") {
            let end = body.find('>').ok_or("a declaration is not closed")?;
            rest = &body[end + 1..];
        } else if let Some(body) = rest.strip_prefix("</") {
            let end = body.find('>').ok_or("an end tag is not closed")?;
            let name = body[..end].trim_end();
            match open.pop() {
                Some(started) if started == name => out.push(Event::End),
                Some(started) => {
                    return Err(format!("</{name}> closes <{started}>"));
                }
                None => return Err(format!("</{name}> closes nothing")),
            }
            rest = &body[end + 1..];
        } else {
            let (start, after) = start_tag(&rest[1..])?;
            if let Event::Start {
                name, empty: false, ..
            } = &start
            {
                open.push(name.clone());
            }
            out.push(start);
            rest = after;
        }
    }
    match open.last() {
        Some(name) => Err(format!("<{name}> is not closed")),
        None => Ok(out),
    }
}

/// Text between tags: kept inside an element unless it is only whitespace,
/// refused outside one.
fn push_text(out: &mut Vec<Event>, text: &str, open: &[String]) -> Result<(), String> {
    if text.trim().is_empty() {
        return Ok(());
    }
    if open.is_empty() {
        return Err("text outside the root element".into());
    }
    out.push(Event::Text(unescape(text)));
    Ok(())
}

/// One start tag, `text` just past its `<`: the event, and the text after
/// its `>`.
fn start_tag(text: &str) -> Result<(Event, &str), String> {
    let name_len = text
        .char_indices()
        .find(|&(_, c)| !name_char(c))
        .map_or(text.len(), |(at, _)| at);
    if name_len == 0 {
        return Err("a `<` starts no tag".into());
    }
    let name = text[..name_len].to_owned();
    let mut rest = &text[name_len..];
    let mut attributes = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            let start = Event::Start {
                name,
                attributes,
                empty: true,
            };
            return Ok((start, after));
        }
        if let Some(after) = rest.strip_prefix('>') {
            let start = Event::Start {
                name,
                attributes,
                empty: false,
            };
            return Ok((start, after));
        }
        let key_len = rest
            .char_indices()
            .find(|&(_, c)| !name_char(c))
            .map_or(rest.len(), |(at, _)| at);
        if key_len == 0 {
            return Err(format!("<{name}> is not closed"));
        }
        let key = rest[..key_len].to_owned();
        rest = rest[key_len..].trim_start();
        rest = rest
            .strip_prefix('=')
            .ok_or_else(|| format!("attribute {key} of <{name}> has no value"))?
            .trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
            .ok_or_else(|| format!("attribute {key} of <{name}> is not quoted"))?;
        let body = &rest[1..];
        let end = body
            .find(quote)
            .ok_or_else(|| format!("attribute {key} of <{name}> is not closed"))?;
        attributes.push((key, unescape(&body[..end])));
        rest = &body[end + 1..];
    }
}

/// C's `atoi`: leading whitespace, a sign, then digits, 0 when there are
/// none; saturated rather than overflowing, which only matters past any band.
fn atoi(text: &str) -> i64 {
    let text = text.trim_start();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let magnitude = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i64, |n, d| {
            n.saturating_mul(10).saturating_add(i64::from(d - b'0'))
        });
    if negative { -magnitude } else { magnitude }
}

/// The per-band metadata of a `GDAL_METADATA` document for an image of
/// `bands` bands, by band, only the bands it says something about.
///
/// # Errors
///
/// Why the document is not well-formed XML; GDAL then reads none of it.
pub(crate) fn read(text: &str, bands: u16) -> Result<Vec<(u16, BandMetadata)>, String> {
    let events = events(text)?;
    let mut out: Vec<(u16, BandMetadata)> = Vec::new();
    let mut depth = 0usize;
    // Where the `GDALMetadata` root is: GDAL reads the first top-level
    // element of that name and no other.
    let mut in_root = false;
    let mut seen_root = false;
    let mut i = 0;
    while i < events.len() {
        match &events[i] {
            Event::Start {
                name,
                attributes,
                empty,
            } => {
                if depth == 0 && !seen_root && name.eq_ignore_ascii_case("GDALMetadata") {
                    seen_root = true;
                    in_root = !empty;
                } else if depth == 1 && in_root && name.eq_ignore_ascii_case("Item") {
                    // The item's value: its one child, when that is text.
                    let value = match (empty, events.get(i + 1), events.get(i + 2)) {
                        (false, Some(Event::Text(text)), Some(Event::End)) => Some(text.as_str()),
                        _ => None,
                    };
                    item(&mut out, attributes, value, bands);
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End => {
                depth -= 1;
                if depth == 0 {
                    in_root = false;
                }
            }
            Event::Text(_) => {}
        }
        i += 1;
    }
    out.sort_by_key(|(band, _)| *band);
    Ok(out)
}

/// One `Item`, applied to the band it names, as GDAL applies it.
fn item(
    out: &mut Vec<(u16, BandMetadata)>,
    attributes: &[(String, String)],
    value: Option<&str>,
    bands: u16,
) {
    let get = |key: &str| {
        attributes
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    };
    let sample = get("sample").map_or(-1, atoi);
    let (Some(_), Some(value)) = (get("name"), value) else {
        return;
    };
    // `sample` -1 (or absent) is the dataset, and one past the last band is
    // skipped, as GDAL skips it.
    let Ok(band) = u16::try_from(sample) else {
        return;
    };
    if band >= bands {
        return;
    }
    let role = get("role").unwrap_or("");
    // GDAL unescapes the value a second time (see the module docs).
    let value = unescape(value);
    let at = match out.iter().position(|(b, _)| *b == band) {
        Some(at) => at,
        None => {
            out.push((band, BandMetadata::default()));
            out.len() - 1
        }
    };
    let meta = &mut out[at].1;
    if role.eq_ignore_ascii_case("scale") {
        meta.scale = Some(nodata_f64(&value));
    } else if role.eq_ignore_ascii_case("offset") {
        meta.offset = Some(nodata_f64(&value));
    } else if role.eq_ignore_ascii_case("unittype") {
        meta.units = Some(value);
    } else if role.eq_ignore_ascii_case("description") {
        meta.description = Some(value);
    } else if meta.is_empty() {
        // An item of another role says nothing this reads.
        out.remove(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(meta: &[(u16, BandMetadata)], b: u16) -> &BandMetadata {
        &meta.iter().find(|(i, _)| *i == b).expect("band").1
    }

    #[test]
    fn reads_what_gdal_writes() {
        let text = r#"<GDALMetadata>
  <Item name="OFFSET" sample="0" role="offset">273.15</Item>
  <Item name="SCALE" sample="0" role="scale">0.01</Item>
  <Item name="UNITTYPE" sample="0" role="unittype">K</Item>
  <Item name="DESCRIPTION" sample="1" role="description">rain &amp;amp; snow</Item>
  <Item name="AREA_OR_POINT">Area</Item>
</GDALMetadata>"#;
        let meta = read(text, 2).expect("well-formed");
        assert_eq!(meta.len(), 2);
        let b0 = band(&meta, 0);
        assert_eq!(
            (b0.scale(), b0.offset(), b0.units()),
            (Some(0.01), Some(273.15), Some("K"))
        );
        // Unescaped twice, as GDAL does.
        assert_eq!(band(&meta, 1).description(), Some("rain & snow"));
    }

    #[test]
    fn follows_gdals_rules_for_odd_items() {
        let text = r#"<?xml version="1.0"?><!-- c --><gdalmetadata>
  <ITEM NAME="S" SAMPLE="x" ROLE="Scale">2.5e1junk</ITEM>
  <Item name="S" sample="0" role="scale">3</Item>
  <Item name="O" sample="5" role="offset">9</Item>
  <Item name="O" sample="-2" role="offset">9</Item>
  <Item sample="0" role="offset">9</Item>
  <Item name="O" sample="0" role="offset"><b/>9</Item>
  <Item name="U" sample="0" role="unittype"></Item>
  <Item name="U" sample="1" role="unittype"><![CDATA[mm/day]]></Item>
  <Item name="X" sample="1" role="colorinterp">Gray</Item>
</gdalmetadata>"#;
        let meta = read(text, 2).expect("well-formed");
        // `sample="x"` is band 0, and the later item for it wins.
        assert_eq!(band(&meta, 0).scale(), Some(3.0));
        // Past the bands, below -1, with no name, or with an element child:
        // none is read, and an empty item has no value.
        assert_eq!(band(&meta, 0).offset(), None);
        assert_eq!(band(&meta, 0).units(), None);
        assert_eq!(band(&meta, 1).units(), Some("mm/day"));
        assert_eq!(meta.len(), 2);
    }

    #[test]
    fn the_first_number_at_the_front_is_the_value() {
        let meta = read(
            r#"<GDALMetadata><Item name="S" sample="0" role="scale">2.5e1junk</Item></GDALMetadata>"#,
            1,
        )
        .expect("well-formed");
        assert_eq!(band(&meta, 0).scale(), Some(25.0));
    }

    #[test]
    fn a_document_that_is_not_well_formed_is_refused_whole() {
        for text in [
            "<GDALMetadata><Item name=\"S\" sample=\"0\" role=\"scale\">2</GDALMetadata>",
            "<GDALMetadata>",
            "<GDALMetadata></Item>",
            "<GDALMetadata><Item name=S>2</Item></GDALMetadata>",
            "<GDALMetadata><Item name=\"S>2</Item></GDALMetadata>",
            "text<GDALMetadata/>",
            "<GDALMetadata><!-- open</GDALMetadata>",
            "< GDALMetadata/>",
        ] {
            assert!(read(text, 1).is_err(), "{text}");
        }
    }

    #[test]
    fn only_the_first_root_of_that_name_is_read() {
        let text = r#"<GDALMetadata/><GDALMetadata><Item name="S" sample="0" role="scale">2</Item></GDALMetadata>"#;
        assert_eq!(read(text, 1).expect("well-formed"), []);
        let nested = r#"<GDALMetadata><Group><Item name="S" sample="0" role="scale">2</Item></Group></GDALMetadata>"#;
        assert_eq!(read(nested, 1).expect("well-formed"), []);
    }

    #[test]
    fn escapes_that_name_nothing_are_kept() {
        assert_eq!(
            unescape("a &b; &#x41; &#66; &#xD800; &"),
            "a &b; A B &#xD800; &"
        );
    }

    #[test]
    fn a_deep_document_costs_no_recursion() {
        let depth = 100_000;
        let text = format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
        assert_eq!(read(&text, 1).expect("well-formed"), []);
    }
}
