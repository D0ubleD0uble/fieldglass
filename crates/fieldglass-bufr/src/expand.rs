//! Expanding section 3's descriptors through Table D into a tree that keeps
//! the replication structure: [`Expansion`].

use crate::Descriptor;
use crate::message::{Refusal, RefusalKind};
use crate::tables;

/// How deep Table D sequences and replications may nest inside each other,
/// counted together. Real messages nest under ten deep; a deeper list is
/// refused as unsupported.
///
/// The limit may rise in a later release, never fall: a message read today
/// stays readable.
pub const MAX_NESTING: usize = 32;

/// How many descriptors an expansion may hold once every fixed replication
/// is written out and each delayed replication's descriptors are counted
/// once, as eccodes counts its `expandedDescriptors`. A longer one is refused
/// as unsupported.
///
/// The limit may rise in a later release, never fall: a message read today
/// stays readable.
pub const MAX_EXPANDED_DESCRIPTORS: u64 = 1 << 20;

/// A message's descriptors after Table D expansion.
///
/// Every Table D sequence is replaced by its members, recursively, with the
/// members the message's master table version gives. A replication stays a
/// node that holds the descriptors it repeats, so the structure a decoder
/// walks, and a report shows, is kept: a fixed replication isn't written out
/// and a delayed one isn't resolved, since its count is in the data.
/// Operators stay in the list where they are, for the decoder to apply.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Expansion {
    nodes: Vec<Node>,
}

impl Expansion {
    /// The expanded descriptors, in order.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
}

/// One descriptor of an [`Expansion`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Node {
    /// A Table B element, `F` = 0. Its definition may be missing from the
    /// tables when an operator 2 06 comes before it.
    Element(Descriptor),
    /// A Table C operator, `F` = 2.
    Operator(Descriptor),
    /// A replication, `F` = 1, and what it repeats.
    Replication(Replication),
}

/// A replication and the descriptors it repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Replication {
    descriptor: Descriptor,
    factor: Option<Descriptor>,
    members: Vec<Node>,
}

impl Replication {
    /// The replication descriptor itself, `1 XX YYY`. `XX` counts the
    /// descriptors it repeats as the message wrote them, before any of them
    /// was expanded.
    pub fn descriptor(&self) -> Descriptor {
        self.descriptor
    }

    /// How many times the members repeat.
    pub fn count(&self) -> ReplicationCount {
        match self.factor {
            Some(factor) => ReplicationCount::Delayed(factor),
            None => ReplicationCount::Fixed(self.descriptor.y()),
        }
    }

    /// The descriptors repeated, expanded.
    pub fn members(&self) -> &[Node] {
        &self.members
    }
}

/// How many times a [`Replication`] repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReplicationCount {
    /// A fixed number, `YYY` of the replication descriptor, 1 to 255.
    Fixed(u8),
    /// A number read from the data, as the element this names: 0 31 000,
    /// 0 31 001 or 0 31 002 for a delayed replication, or 0 31 011 or
    /// 0 31 012 for a delayed repetition, which reads the data once and
    /// repeats it.
    Delayed(Descriptor),
}

/// The delayed replication and repetition factors, 0 31 000, 001, 002, 011
/// and 012, which are what may follow `1 XX 000`.
fn is_delayed_factor(descriptor: Descriptor) -> bool {
    descriptor.f() == 0 && descriptor.x() == 31 && matches!(descriptor.y(), 0 | 1 | 2 | 11 | 12)
}

/// The operators the reader applies: 2 01, 2 02, 2 03, 2 05, 2 06, 2 07 and
/// 2 08 (ADR-0020 decision 1).
fn operator_in_scope(x: u8) -> bool {
    matches!(x, 1..=3 | 5..=8)
}

/// What a walk makes of the descriptors it accepts: the tree, or nothing,
/// when only the refusal and the count are wanted.
trait Build {
    type List: Default;
    fn element(list: &mut Self::List, descriptor: Descriptor);
    fn operator(list: &mut Self::List, descriptor: Descriptor);
    fn replication(
        list: &mut Self::List,
        descriptor: Descriptor,
        factor: Option<Descriptor>,
        members: Self::List,
    );
    fn extend(list: &mut Self::List, members: Self::List);
}

/// Builds the [`Expansion`] tree.
struct Tree;

impl Build for Tree {
    type List = Vec<Node>;
    fn element(list: &mut Vec<Node>, descriptor: Descriptor) {
        list.push(Node::Element(descriptor));
    }
    fn operator(list: &mut Vec<Node>, descriptor: Descriptor) {
        list.push(Node::Operator(descriptor));
    }
    fn replication(
        list: &mut Vec<Node>,
        descriptor: Descriptor,
        factor: Option<Descriptor>,
        members: Vec<Node>,
    ) {
        list.push(Node::Replication(Replication {
            descriptor,
            factor,
            members,
        }));
    }
    fn extend(list: &mut Vec<Node>, members: Vec<Node>) {
        list.extend(members);
    }
}

/// Builds nothing: the walk only checks and counts.
struct Check;

impl Build for Check {
    type List = ();
    fn element((): &mut (), _: Descriptor) {}
    fn operator((): &mut (), _: Descriptor) {}
    fn replication((): &mut (), _: Descriptor, _: Option<Descriptor>, (): ()) {}
    fn extend((): &mut (), (): ()) {}
}

/// What a walk carries from one descriptor to the next, in walk order.
struct Walk {
    version: u8,
    /// Descriptors so far, counted as [`MAX_EXPANDED_DESCRIPTORS`] counts.
    count: u64,
    /// A 2 06 YYY that the next descriptor, an element, answers to.
    pending_local_width: Option<Descriptor>,
    /// The first cause found that stops a decode but not the expansion.
    refusal: Option<Refusal>,
    /// The innermost Table D sequence whose members are being walked, when
    /// the walk is inside one: a fault found there is the table's.
    within: Option<Descriptor>,
}

impl Walk {
    fn add(&mut self, times: u64) -> Result<(), Refusal> {
        self.count = self.count.saturating_add(times);
        if self.count > MAX_EXPANDED_DESCRIPTORS {
            return Err(Refusal::unsupported(format!(
                "the descriptors expand to more than {MAX_EXPANDED_DESCRIPTORS}, this reader's limit"
            )));
        }
        Ok(())
    }

    fn note(&mut self, refusal: Refusal) {
        self.refusal.get_or_insert(refusal);
    }
}

/// Expand `descriptors` with the tables of master table version `version`
/// (the version used, not the one named).
///
/// `Err` when the list can't be expanded: a sequence the tables don't
/// define or can't expand, a replication or a 2 06 that the list doesn't
/// complete, or a size past [`MAX_NESTING`] or [`MAX_EXPANDED_DESCRIPTORS`].
/// A fault inside a sequence's members is the table's, and refused as
/// unsupported, naming the sequence and the version. Otherwise the
/// expansion, and the first cause it found that stops a decode without
/// stopping the expansion: an element the tables don't define with no 2 06
/// before it, or an operator this reader doesn't apply.
pub(crate) fn expand(
    descriptors: &[Descriptor],
    version: u8,
) -> Result<(Expansion, Option<Refusal>), Refusal> {
    walk::<Tree>(descriptors, version).map(|(nodes, refusal)| (Expansion { nodes }, refusal))
}

/// What [`expand`] would refuse, without building the expansion: the
/// refusal, fatal or not, if there is one.
pub(crate) fn check(descriptors: &[Descriptor], version: u8) -> Option<Refusal> {
    match walk::<Check>(descriptors, version) {
        Ok(((), refusal)) => refusal,
        Err(refusal) => Some(refusal),
    }
}

fn walk<B: Build>(
    descriptors: &[Descriptor],
    version: u8,
) -> Result<(B::List, Option<Refusal>), Refusal> {
    let mut walk = Walk {
        version,
        count: 0,
        pending_local_width: None,
        refusal: None,
        within: None,
    };
    let nodes = expand_list::<B>(descriptors, 0, 1, &mut walk)?;
    if let Some(operator) = walk.pending_local_width {
        return Err(Refusal::malformed(format!(
            "operator {operator} ends the descriptors, with no element after it to describe"
        ))
        .naming(operator));
    }
    Ok((nodes, walk.refusal))
}

/// One list of descriptors, `depth` sequences or replications deep, each of
/// whose descriptors stands for `times` once fixed replications are written
/// out.
fn expand_list<B: Build>(
    list: &[Descriptor],
    depth: usize,
    times: u64,
    walk: &mut Walk,
) -> Result<B::List, Refusal> {
    let mut nodes = B::List::default();
    let mut i = 0;
    while let Some(&descriptor) = list.get(i) {
        if let Some(operator) = walk.pending_local_width
            && descriptor.f() != 0
        {
            return Err(Refusal::malformed(format!(
                "operator {operator} is followed by {descriptor}, not by the element it describes"
            ))
            .naming(operator));
        }
        match descriptor.f() {
            0 => {
                walk.add(times)?;
                if walk.pending_local_width.take().is_none()
                    && tables::element(descriptor, walk.version).is_none()
                {
                    walk.note(undefined_element(descriptor, walk.version, walk.within));
                }
                B::element(&mut nodes, descriptor);
                i += 1;
            }
            1 => {
                walk.add(times)?;
                let x = usize::from(descriptor.x());
                if x == 0 {
                    return Err(Refusal::malformed(format!(
                        "replication {descriptor} repeats no descriptors"
                    ))
                    .naming(descriptor));
                }
                let mut start = i + 1;
                let factor = if descriptor.y() == 0 {
                    match list.get(start) {
                        Some(&factor) if is_delayed_factor(factor) => {
                            start += 1;
                            walk.add(times)?;
                            Some(factor)
                        }
                        _ => {
                            return Err(Refusal::malformed(format!(
                                "delayed replication {descriptor} is not followed by a delayed replication factor (0 31 000, 001, 002, 011 or 012)"
                            ))
                            .naming(descriptor));
                        }
                    }
                } else {
                    None
                };
                let end = start + x;
                if end > list.len() {
                    return Err(Refusal::malformed(format!(
                        "replication {descriptor} repeats the next {x} descriptors, and only {} follow it",
                        list.len() - start
                    ))
                    .naming(descriptor));
                }
                let repeat = times.saturating_mul(u64::from(if factor.is_some() {
                    1
                } else {
                    descriptor.y()
                }));
                let members = nested(depth, descriptor, walk, |walk| {
                    expand_list::<B>(&list[start..end], depth + 1, repeat, walk)
                })?;
                if let Some(operator) = walk.pending_local_width {
                    return Err(Refusal::malformed(format!(
                        "operator {operator} ends the descriptors replication {descriptor} repeats, with no element after it to describe"
                    ))
                    .naming(operator));
                }
                B::replication(&mut nodes, descriptor, factor, members);
                i = end;
            }
            2 => {
                walk.add(times)?;
                let x = descriptor.x();
                if !operator_in_scope(x) {
                    walk.note(operator_out_of_scope(descriptor));
                }
                if x == 6 {
                    walk.pending_local_width = Some(descriptor);
                }
                B::operator(&mut nodes, descriptor);
                i += 1;
            }
            _ => {
                let Some(members) = tables::sequence(descriptor, walk.version) else {
                    return Err(Refusal::unsupported(format!(
                        "sequence {descriptor} is not in Table D of master table version {}{}",
                        walk.version,
                        local_note(descriptor)
                    ))
                    .naming(descriptor));
                };
                // The sequence descriptor itself isn't kept, so only its
                // members count.
                let outer = walk.within.replace(descriptor);
                let inner = nested(depth, descriptor, walk, |walk| {
                    expand_list::<B>(members, depth + 1, times, walk)
                })
                .map_err(|refusal| table_fault(refusal, descriptor, walk.version))?;
                walk.within = outer;
                B::extend(&mut nodes, inner);
                i += 1;
            }
        }
    }
    Ok(nodes)
}

/// Run `inner` one level deeper than `depth`, refusing past [`MAX_NESTING`].
fn nested<T>(
    depth: usize,
    descriptor: Descriptor,
    walk: &mut Walk,
    inner: impl FnOnce(&mut Walk) -> Result<T, Refusal>,
) -> Result<T, Refusal> {
    if depth >= MAX_NESTING {
        return Err(Refusal::unsupported(format!(
            "{descriptor} nests sequences and replications more than {MAX_NESTING} deep, this reader's limit"
        ))
        .naming(descriptor));
    }
    inner(walk)
}

/// Whether a descriptor is in the part of its table reserved for local use:
/// class 48 to 63, or entry 192 to 255 (Table B notes 5 and 6, and the same
/// for Table D).
fn is_local(descriptor: Descriptor) -> bool {
    descriptor.x() >= 48 || descriptor.y() >= 192
}

fn local_note(descriptor: Descriptor) -> &'static str {
    if is_local(descriptor) {
        ": it is reserved for local use, and this reader has no local tables"
    } else {
        ""
    }
}

fn undefined_element(descriptor: Descriptor, version: u8, within: Option<Descriptor>) -> Refusal {
    let reason = match within {
        Some(sequence) => format!(
            "Table D entry {sequence} of master table version {version}, as bundled here, names element {descriptor}, which is not in Table B of that version{}",
            local_note(descriptor)
        ),
        None => format!(
            "element {descriptor} is not in Table B of master table version {version}{}",
            local_note(descriptor)
        ),
    };
    Refusal::unsupported(reason).naming(descriptor)
}

/// A structural fault found inside the members of Table D entry `sequence`
/// is the bundled table's, not the message's: the message only named the
/// sequence. It is refused as unsupported, naming the entry and version.
fn table_fault(refusal: Refusal, sequence: Descriptor, version: u8) -> Refusal {
    if refusal.kind != RefusalKind::Malformed {
        return refusal;
    }
    Refusal::unsupported(format!(
        "Table D entry {sequence} of master table version {version}, as bundled here, can't be expanded: {}",
        refusal.reason
    ))
    .naming(sequence)
}

fn operator_out_of_scope(descriptor: Descriptor) -> Refusal {
    let reason = match tables::operator(descriptor) {
        Some(op) => format!(
            "operator {descriptor} ({}) is not one this reader applies",
            op.name()
        ),
        None => format!("operator {descriptor} is not in Table C"),
    };
    Refusal::unsupported(reason).naming(descriptor)
}
