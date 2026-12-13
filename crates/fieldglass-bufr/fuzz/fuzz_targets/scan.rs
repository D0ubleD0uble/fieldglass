//! libFuzzer target for the BUFR message scan, sections 0 to 3 and the
//! descriptor expansion (#1994).
//!
//! The scan follows lengths the file states: each message's total length,
//! each section's length, and a descriptor list that Table D sequences and
//! replications expand. This opens arbitrary bytes, walks everything the
//! result exposes and expands every message, and asserts nothing panics,
//! the messages lie inside the source in file order, and every section a
//! message reports lies inside it.

#![no_main]

use libfuzzer_sys::fuzz_target;

use fieldglass_bufr::{BufrReader, Node, MAX_EXPANDED_DESCRIPTORS};

/// Count an expansion's nodes, so the walk reaches every one.
fn count(nodes: &[Node]) -> u64 {
    nodes
        .iter()
        .map(|node| match node {
            Node::Replication(r) => 1 + count(r.members()),
            _ => 1,
        })
        .sum()
}

fuzz_target!(|data: &[u8]| {
    let size = data.len() as u64;
    let reader = BufrReader::from_bytes(data.to_vec()).expect("only a source error fails");
    let mut last: Option<u64> = None;
    for (index, message) in reader.messages().iter().enumerate() {
        assert_eq!(message.index(), index);
        assert!(message.offset() + 4 <= size);
        assert!(last.map_or(true, |l| message.offset() > l));
        last = Some(message.offset());
        assert_eq!(&data[message.offset() as usize..][..4], b"BUFR");
        let end = message
            .length()
            .map_or(size, |len| (message.offset() + len).min(size));
        for range in [message.local_section(), message.data_section()]
            .into_iter()
            .flatten()
        {
            assert!(range.start >= message.offset() && range.start + range.len <= end);
        }
        if message.description().is_some() {
            assert!(message.identification().is_some());
        }
        if let Some(refusal) = message.refusal() {
            assert!(!refusal.reason().is_empty());
        }
        match reader.expanded_descriptors(index) {
            Ok(expansion) => assert!(count(expansion.nodes()) <= MAX_EXPANDED_DESCRIPTORS),
            Err(_) => assert!(message.refusal().is_some()),
        }
    }
    assert!(reader.message(reader.message_count()).is_err());
});
