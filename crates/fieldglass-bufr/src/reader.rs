//! [`BufrReader`]: the message scan, sections 0 to 3, the descriptor
//! expansion, and section 4's subsets.

use std::collections::HashMap;
use std::sync::OnceLock;

use fieldglass_core::bytes::{FileCursor, find_forward, read_at, read_head};
use fieldglass_core::{ByteRange, ByteSource, FieldglassError, FieldglassErrorLocation};

use crate::Descriptor;
use crate::decode::{Decoder, Layout, Subset};
use crate::expand::{self, Expansion};
use crate::message::{DataDescription, Identification, Message, Refusal, TypicalTime, Year};

/// Section 0's length: `BUFR`, the total length in three octets, the edition.
const SECTION_0_LEN: usize = 8;

/// Section 5, which ends every message.
const END_MARKER: &[u8; 4] = b"7777";

/// The shortest section 1 each edition has: octets 1 to 17 in edition 3, to
/// minute, and 1 to 22 in edition 4, to second.
const SECTION_1_MIN: [u64; 2] = [17, 22];

/// The shortest section 3: its length, a reserved octet, the subset count
/// and the flags.
const SECTION_3_MIN: u64 = 7;

/// The data category of a message that carries BUFR tables (Table A).
const TABLES_CATEGORY: u8 = 11;

/// Reads the messages of a BUFR file through a [`ByteSource`].
///
/// Opening it scans the source for `BUFR`, reads sections 0 to 3 of each
/// message found, and expands its descriptors to see whether anything stands
/// in the way of a decode. Section 4's data is read when a subset is asked
/// for.
#[derive(Debug)]
pub struct BufrReader<S = Vec<u8>> {
    source: S,
    messages: Vec<Message>,
    /// What the first read of one of each message's subsets found
    /// (ADR-0020 decision 5).
    walked: Vec<OnceLock<Walked>>,
}

/// What the first walk of a message's section 4 found.
#[derive(Debug)]
enum Walked {
    Uncompressed(Starts),
    Compressed(Shared),
}

/// What every subset of a compressed message shares: the same descriptors,
/// replication counts included, so one walk checks them all.
#[derive(Debug)]
struct Shared {
    /// What one subset's walk visits, counted as
    /// [`MAX_SUBSET_DESCRIPTORS`](crate::MAX_SUBSET_DESCRIPTORS) counts it.
    walk: u64,
    /// Why the subsets can't be read, when they can't: section 4 ends
    /// early, the subsets disagree on a delayed replication count, or a
    /// bound is passed.
    failure: Option<Refusal>,
}

/// Where an uncompressed message's subsets start in section 4, as far as
/// they could be read.
#[derive(Debug)]
struct Starts {
    /// Each subset's first bit, from the start of section 4's data, and
    /// what the subsets before it visited.
    at: Vec<(u64, u64)>,
    /// The first bit after the last subset, when every subset was read.
    end: Option<u64>,
    /// The first subset that couldn't be read, and why. `at` holds its
    /// start, and no later one.
    failure: Option<(usize, Refusal)>,
}

impl BufrReader<Vec<u8>> {
    /// [`from_source`](BufrReader::from_source) over bytes in memory.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, FieldglassError> {
        Self::from_source(bytes)
    }
}

impl<S: ByteSource> BufrReader<S> {
    /// Scan `source` for every BUFR message and read sections 0 to 3 of
    /// each.
    ///
    /// Bytes before, between and after messages, such as the WMO
    /// abbreviated headings of a GTS bulletin, are stepped over. A message
    /// is stepped over by the total length its section 0 states, when that
    /// length ends in `7777` inside the source and sections 1 to 4 fill it
    /// exactly. When it doesn't, the message
    /// is listed with a [`Refusal`](crate::Refusal) and the scan looks for
    /// the next `BUFR` from just after this one, so one broken message
    /// doesn't hide the rest. Edition 0 and 1 state no total length, so the
    /// scan does the same after one. So a whole message found inside a
    /// damaged one is listed as its own message, as eccodes lists it, while
    /// the damaged one is refused.
    ///
    /// Every `BUFR` found is listed, readable or not. A source with none
    /// opens with no messages. The only error is one the source returns.
    pub fn from_source(source: S) -> Result<Self, FieldglassError> {
        let messages = scan(&source)?;
        let walked = messages.iter().map(|_| OnceLock::new()).collect();
        Ok(Self {
            source,
            messages,
            walked,
        })
    }

    /// Where the reader's bytes come from.
    pub fn source(&self) -> &S {
        &self.source
    }

    /// How many messages the scan found. Indices run `0..this`.
    pub fn message_count(&self) -> usize {
        self.messages.len()
    }

    /// Every message the scan found, in file order.
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Message `index`, or [`FieldglassError::OutOfRange`].
    pub fn message(&self, index: usize) -> Result<&Message, FieldglassError> {
        self.messages.get(index).ok_or(FieldglassError::OutOfRange {
            index,
            bound: self.messages.len(),
        })
    }

    /// Message `index`'s descriptors after Table D expansion, read with the
    /// master table version the message names, as
    /// [`Identification::master_table_version_used`] resolves it.
    ///
    /// An error when there is no list to expand, or it can't be expanded: a
    /// message whose section 3 wasn't read (see
    /// [`Message::description`]), a master table other than 0, a sequence
    /// the tables don't define or can't expand, a replication the list
    /// doesn't complete, or a size past [`MAX_NESTING`](crate::MAX_NESTING) or
    /// [`MAX_EXPANDED_DESCRIPTORS`](crate::MAX_EXPANDED_DESCRIPTORS).
    ///
    /// A message whose list expands may still be refused: an element its
    /// tables don't define, or an operator this reader doesn't apply. The
    /// expansion is returned, and [`Message::refusal`] says why it can't be
    /// decoded.
    ///
    /// The expansion is worked out again on each call.
    pub fn expanded_descriptors(&self, index: usize) -> Result<Expansion, FieldglassError> {
        let message = self.message(index)?;
        let located = |e: FieldglassError| {
            e.at(FieldglassErrorLocation::message(index).at_offset(message.offset))
        };
        let descriptors = message.description.as_ref().and_then(|d| d.descriptors());
        let (identification, descriptors) = match (&message.identification, descriptors) {
            (Some(i), Some(d)) => (i, d),
            _ => {
                return Err(located(match message.refusal_error() {
                    Some(e) => e,
                    None => FieldglassError::Parse("section 3 was not read".into()),
                }));
            }
        };
        let Some(version) = identification.master_table_version_used() else {
            return Err(located(master_table_refusal(identification).to_error()));
        };
        expand::expand(descriptors, version)
            .map(|(expansion, _)| expansion)
            .map_err(|refusal| located(refusal.to_error()))
    }

    /// Subset `subset` of message `index`, counting both from 0: one
    /// report, as its entries.
    ///
    /// A compressed message's subset reads exactly as it would from the
    /// same message uncompressed. Each element is stored once for all the
    /// subsets, as a local reference value, an increment width, and one
    /// increment per subset (Regulation 94.6.3, note 2), and the subset's
    /// value is the reference plus its increment.
    ///
    /// The first call for an uncompressed message reads its section 4 once
    /// through, to find where each subset starts, and keeps those places,
    /// so a later call reads only its own subset's bits. The first call for
    /// a compressed message walks its section 4 once to check it, every
    /// subset's delayed replication counts included; each call then reads
    /// the whole section, stepping over the other subsets' increments.
    ///
    /// An error when the message has a [`refusal`](Message::refusal), when
    /// `subset` is not below its subset count
    /// ([`FieldglassError::OutOfRange`]), and when its data can't be read:
    /// section 4 ends inside a subset, an operator gives an element a width
    /// the reader can't read, a compressed message's subsets disagree on a
    /// delayed replication count (malformed), or the replications resolve
    /// past [`MAX_SUBSET_DESCRIPTORS`](crate::MAX_SUBSET_DESCRIPTORS) or
    /// [`MAX_MESSAGE_DESCRIPTORS`](crate::MAX_MESSAGE_DESCRIPTORS). In an
    /// uncompressed message, a subset after one that can't be read can't be
    /// found, and fails with that subset's cause. In a compressed one, a
    /// fault found by the check fails every subset.
    pub fn subset(&self, index: usize, subset: usize) -> Result<Subset, FieldglassError> {
        let message = self.message(index)?;
        let located = |e: FieldglassError| {
            e.at(FieldglassErrorLocation::message(index).at_offset(message.offset))
        };
        if let Some(error) = message.refusal_error() {
            return Err(error);
        }
        let (Some(identification), Some(description), Some(data)) = (
            &message.identification,
            &message.description,
            message.data_section,
        ) else {
            return Err(located(FieldglassError::Parse(
                "sections 1 to 4 were not read".into(),
            )));
        };
        let count = usize::from(description.subset_count);
        if subset >= count {
            return Err(FieldglassError::OutOfRange {
                index: subset,
                bound: count,
            });
        }
        // A message with no refusal names master table 0, and its
        // descriptors expand: `content_refusal` found nothing.
        let (Some(version), Some(descriptors)) = (
            identification.master_table_version_used(),
            description.descriptors(),
        ) else {
            return Err(located(FieldglassError::Parse(
                "section 3 was not read".into(),
            )));
        };
        let (expansion, _) =
            expand::expand(descriptors, version).map_err(|refusal| located(refusal.to_error()))?;
        // Section 4's data, after its four-octet header.
        let data = ByteRange::new(data.start + 4, data.len.saturating_sub(4));
        let walked = match self.walked[index].get() {
            Some(walked) => walked,
            None => {
                let bytes = read_at(&self.source, data.start, checked(data.len)?)?;
                let found = if description.compressed {
                    Walked::Compressed(check_compressed(&bytes, &expansion, version, count))
                } else {
                    Walked::Uncompressed(find_starts(&bytes, &expansion, version, count))
                };
                self.walked[index].get_or_init(|| found)
            }
        };
        let starts = match walked {
            Walked::Uncompressed(starts) => starts,
            Walked::Compressed(shared) => {
                if let Some(refusal) = &shared.failure {
                    return Err(located(subset_error(subset, &refusal.reason, refusal)));
                }
                let bytes = read_at(&self.source, data.start, checked(data.len)?)?;
                let layout = Layout::Compressed {
                    subsets: count as u64,
                    subset: subset as u64,
                    check: false,
                };
                // Each subset before this one walks as far.
                let spent = shared.walk.saturating_mul(subset as u64);
                return Decoder::new(&bytes, 0, layout, version, spent)
                    .subset::<true>(&expansion)
                    .map_err(|refusal| located(subset_error(subset, &refusal.reason, &refusal)));
            }
        };
        let Some(&(start, spent)) = starts.at.get(subset) else {
            let (failed, refusal) = starts
                .failure
                .as_ref()
                .expect("a subset is missing only after one that failed");
            return Err(located(subset_error(
                subset,
                &format!(
                    "it comes after subset {failed}, which can't be read: {}",
                    refusal.reason
                ),
                refusal,
            )));
        };
        // Only this subset's octets: up to where the next starts, or to the
        // end of the section for the last, or one that failed.
        let end = match (starts.at.get(subset + 1), starts.end) {
            (Some(&(next, _)), _) => next,
            (None, Some(end)) if starts.failure.is_none() => end,
            _ => data.len * 8,
        };
        let first = start / 8;
        let bytes = read_at(
            &self.source,
            data.start + first,
            checked(end.div_ceil(8) - first)?,
        )?;
        Decoder::new(&bytes, start % 8, Layout::Uncompressed, version, spent)
            .subset::<true>(&expansion)
            .map_err(|refusal| located(subset_error(subset, &refusal.reason, &refusal)))
    }
}

/// Walk a compressed message of `count` subsets through `data`, section 4
/// after its header, once: every element's increments are stepped over, and
/// every delayed replication factor's are read to check the subsets agree.
/// The subsets share every count, so what this walk reads is what each
/// subset's does.
fn check_compressed(data: &[u8], expansion: &Expansion, version: u8, count: usize) -> Shared {
    let layout = Layout::Compressed {
        subsets: count as u64,
        subset: 0,
        check: true,
    };
    let mut decoder = Decoder::new(data, 0, layout, version, 0);
    let failure = decoder.subset::<false>(expansion).err();
    Shared {
        walk: decoder.spent_on_subset(),
        failure,
    }
}

/// Walk an uncompressed message's `count` subsets through `data`, section
/// 4 after its header, to find where each starts.
fn find_starts(data: &[u8], expansion: &Expansion, version: u8, count: usize) -> Starts {
    let mut at = Vec::new();
    let mut decoder = Decoder::new(data, 0, Layout::Uncompressed, version, 0);
    for subset in 0..count {
        at.push((decoder.position(), decoder.spent()));
        if let Err(refusal) = decoder.subset::<false>(expansion) {
            return Starts {
                at,
                end: None,
                failure: Some((subset, refusal)),
            };
        }
    }
    Starts {
        at,
        end: Some(decoder.position()),
        failure: None,
    }
}

/// A subset's refusal as the error its read fails with, `reason` prefixed
/// by the subset.
fn subset_error(subset: usize, reason: &str, refusal: &Refusal) -> FieldglassError {
    let mut refusal = refusal.clone();
    refusal.reason = format!("subset {subset}: {reason}");
    refusal.to_error()
}

/// Every message in `source`, in order.
fn scan<S: ByteSource + ?Sized>(source: &S) -> Result<Vec<Message>, FieldglassError> {
    let mut messages = Vec::new();
    let mut expanded = Expanded::default();
    let mut from = 0u64;
    while let Some(offset) = find_forward(source, from, 4, |w| w == b"BUFR")? {
        let (message, next) = read_message(source, offset, messages.len(), &mut expanded)?;
        messages.push(message);
        from = next;
    }
    Ok(messages)
}

/// The message whose `BUFR` is at `offset`, and where the scan goes on.
fn read_message<S: ByteSource + ?Sized>(
    source: &S,
    offset: u64,
    index: usize,
    expanded: &mut Expanded,
) -> Result<(Message, u64), FieldglassError> {
    let size = source.size();
    let resync = offset + 4;
    let mut message = Message {
        index,
        offset,
        length: None,
        edition: None,
        identification: None,
        description: None,
        local_section: None,
        data_section: None,
        refusal: None,
    };
    let head = read_head(source, offset, SECTION_0_LEN)?;
    if head.len() < SECTION_0_LEN {
        message.refusal = Some(Refusal::malformed(format!(
            "the source ends {} bytes after `BUFR`, inside section 0",
            head.len() - 4
        )));
        return Ok((message, resync));
    }
    let edition = head[7];
    message.edition = Some(edition);
    if edition < 2 {
        // Octets 5 to 7 are section 1's length here, not the message's.
        message.refusal = Some(Refusal::unsupported(format!(
            "edition {edition} is not read: this reader reads editions 3 and 4"
        )));
        return Ok((message, resync));
    }
    let length = u64::from(u24(&head[4..7]));
    message.length = Some(length);
    let end = offset.saturating_add(length);
    let ends_in_marker = length >= (SECTION_0_LEN + END_MARKER.len()) as u64
        && end <= size
        && &*read_at(source, end - 4, 4)? == END_MARKER;
    if !ends_in_marker {
        message.refusal = Some(Refusal::malformed(if end > size {
            format!(
                "section 0 states a length of {length} bytes, and the source ends {} bytes after the message starts",
                size - offset
            )
        } else {
            format!("the {length} bytes section 0 states don't end in `7777`")
        }));
    }
    let next = if ends_in_marker { end } else { resync };
    if !matches!(edition, 3 | 4) {
        message.refusal.get_or_insert_with(|| {
            Refusal::unsupported(format!(
                "edition {edition} is not read: this reader reads editions 3 and 4"
            ))
        });
        return Ok((message, next));
    }
    // A message whose length is wrong is still read as far as its sections
    // allow, within the bytes there are.
    let sections_end = if ends_in_marker {
        end - 4
    } else {
        end.min(size)
    };
    let mut list = None;
    let problem = read_sections(source, &mut message, edition, sections_end, &mut list)?;
    if !ends_in_marker {
        return Ok((message, next));
    }
    if problem.is_some() {
        // The stated length may end on a later message's `7777`: trust it
        // only when the sections walk cleanly to it.
        message.refusal = problem;
        return Ok((message, resync));
    }
    // Only now is the descriptor list read: the message is whole, and the
    // scan steps past it, so each byte of the list is read once.
    if let (Some(list), Some(description)) = (list, message.description.as_mut()) {
        let bytes = read_at(source, list.start, checked(list.len)?)?;
        // A section of odd length past octet 7 ends in a pad octet, which
        // edition 3 asks for to make the length even.
        description.descriptors = Some(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| Descriptor::from_bits(u16::from_be_bytes(pair)))
                .collect(),
        );
    }
    message.refusal = content_refusal(&message, expanded);
    Ok((message, next))
}

/// Read sections 1 to 4 of an edition `edition` message into `message`, up
/// to `end`, the first byte after section 4. A structure that doesn't fit is
/// returned as the refusal; the sections read before it stay read. Section
/// 3's descriptor list isn't read: its range goes in `descriptor_list`.
fn read_sections<S: ByteSource + ?Sized>(
    source: &S,
    message: &mut Message,
    edition: u8,
    end: u64,
    descriptor_list: &mut Option<ByteRange>,
) -> Result<Option<Refusal>, FieldglassError> {
    let start = message.offset + SECTION_0_LEN as u64;
    if start > end {
        return Ok(Some(Refusal::malformed(
            "the message is too short to hold section 1",
        )));
    }
    let mut cursor = FileCursor::within(source, start, end)?;

    let min = SECTION_1_MIN[usize::from(edition == 4)];
    let section_1 = match section(&mut cursor, 1, min)? {
        Ok((head, _)) => head,
        Err(refusal) => return Ok(Some(refusal)),
    };
    let identification = identification(&section_1, edition);
    let has_local_section = identification.has_local_section;
    message.identification = Some(identification);

    if has_local_section {
        let at = cursor.position();
        match section_length(&mut cursor, 2, 4)? {
            Ok(len) => {
                message.local_section = Some(ByteRange::new(at, len));
                cursor.skip(checked(len)?)?;
            }
            Err(refusal) => return Ok(Some(refusal)),
        }
    }

    let (section_3, list) = match section(&mut cursor, 3, SECTION_3_MIN)? {
        Ok(read) => read,
        Err(refusal) => return Ok(Some(refusal)),
    };
    *descriptor_list = Some(list);
    message.description = Some(DataDescription {
        subset_count: u16::from_be_bytes([section_3[4], section_3[5]]),
        observed: section_3[6] & 0x80 != 0,
        compressed: section_3[6] & 0x40 != 0,
        // Read once the message is known whole: see `read_message`.
        descriptors: None,
    });

    let at = cursor.position();
    match section_length(&mut cursor, 4, 4)? {
        Ok(len) => {
            message.data_section = Some(ByteRange::new(at, len));
            cursor.skip(checked(len)?)?;
        }
        Err(refusal) => return Ok(Some(refusal)),
    }
    if cursor.remaining() != 0 {
        return Ok(Some(Refusal::malformed(format!(
            "sections 0 to 5 add up to {} bytes less than the length section 0 states",
            cursor.remaining()
        ))));
    }
    Ok(None)
}

/// The length a section's first three octets state, when it is at least
/// `min` and fits in what is left of the message. Only an error from the
/// source is an `Err`.
fn section_length<S: ByteSource + ?Sized>(
    cursor: &mut FileCursor<'_, S>,
    number: u8,
    min: u64,
) -> Result<Result<u64, Refusal>, FieldglassError> {
    let left = cursor.remaining();
    if left < 3 {
        return Ok(Err(Refusal::malformed(format!(
            "the message ends before section {number}"
        ))));
    }
    let len = u64::from(u24(cursor.peek_up_to(3)?));
    Ok(if len < min {
        Err(Refusal::malformed(format!(
            "section {number} states a length of {len} bytes, shorter than its {min}"
        )))
    } else if len > left {
        Err(Refusal::malformed(format!(
            "section {number} states a length of {len} bytes, and only {left} are left in the message"
        )))
    } else {
        Ok(len)
    })
}

/// The first `min` bytes of a section, its fixed fields, with the cursor
/// moved past the rest, and the range of the rest. Reading only the fixed
/// fields keeps the scan's work per `BUFR` found independent of the lengths
/// it states, which a crafted file can make as long as the file.
fn section<S: ByteSource + ?Sized>(
    cursor: &mut FileCursor<'_, S>,
    number: u8,
    min: u64,
) -> Result<Result<(Vec<u8>, ByteRange), Refusal>, FieldglassError> {
    Ok(match section_length(cursor, number, min)? {
        Ok(len) => {
            let head = cursor.take(checked(min)?)?.to_vec();
            let rest = ByteRange::new(cursor.position(), len - min);
            cursor.skip(checked(len - min)?)?;
            Ok((head, rest))
        }
        Err(refusal) => Err(refusal),
    })
}

/// Section 1, already checked to be as long as its edition's shortest.
fn identification(s: &[u8], edition: u8) -> Identification {
    if edition == 3 {
        Identification {
            master_table: s[3],
            sub_center: u16::from(s[4]),
            center: u16::from(s[5]),
            update_sequence: s[6],
            has_local_section: s[7] & 0x80 != 0,
            data_category: s[8],
            international_subcategory: None,
            local_subcategory: s[9],
            master_table_version: s[10],
            local_table_version: s[11],
            typical_time: TypicalTime {
                year: Year::OfCentury(s[12]),
                month: s[13],
                day: s[14],
                hour: s[15],
                minute: s[16],
                second: None,
            },
        }
    } else {
        Identification {
            master_table: s[3],
            center: u16::from_be_bytes([s[4], s[5]]),
            sub_center: u16::from_be_bytes([s[6], s[7]]),
            update_sequence: s[8],
            has_local_section: s[9] & 0x80 != 0,
            data_category: s[10],
            international_subcategory: Some(s[11]),
            local_subcategory: s[12],
            master_table_version: s[13],
            local_table_version: s[14],
            typical_time: TypicalTime {
                year: Year::Full(u16::from_be_bytes([s[15], s[16]])),
                month: s[17],
                day: s[18],
                hour: s[19],
                minute: s[20],
                second: Some(s[21]),
            },
        }
    }
}

/// What a well-formed message's section 1 and descriptors show that stops
/// a decode.
fn content_refusal(message: &Message, expanded: &mut Expanded) -> Option<Refusal> {
    let identification = message.identification.as_ref()?;
    let descriptors = message.description.as_ref()?.descriptors()?;
    let Some(version) = identification.master_table_version_used() else {
        return Some(master_table_refusal(identification));
    };
    if identification.data_category == TABLES_CATEGORY {
        return Some(Refusal::unsupported(
            "the message carries BUFR tables (data category 11), which this reader lists and does not apply",
        ));
    }
    let lists = expanded.entry(version).or_default();
    if let Some(refusal) = lists.get(descriptors) {
        return refusal.clone();
    }
    let refusal = expand::check(descriptors, version);
    lists.insert(descriptors.to_vec(), refusal.clone());
    refusal
}

/// What expanding a descriptor list with a version's tables found, by
/// version and then list, kept for the scan: a file's messages mostly share
/// one list, so it is walked once.
type Expanded = HashMap<u8, HashMap<Vec<Descriptor>, Option<Refusal>>>;

fn master_table_refusal(identification: &Identification) -> Refusal {
    Refusal::unsupported(format!(
        "master table {} is not read: the tables here are master table 0's (meteorology)",
        identification.master_table
    ))
}

/// Three octets, most significant first.
fn u24(b: &[u8]) -> u32 {
    u32::from_be_bytes([0, b[0], b[1], b[2]])
}

/// A section length, at most three octets, as a `usize`.
fn checked(len: u64) -> Result<usize, FieldglassError> {
    fieldglass_core::bytes::checked_usize(len, "BUFR section length")
}
