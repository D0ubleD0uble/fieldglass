//! Per-dataset shape + element type (issue #39, under #33). Ties together the
//! dataspace and datatype message decoders: given a dataset's object-header
//! address, walk the header and decode its Dataspace (`0x0001`) and Datatype
//! (`0x0003`) messages. This is the hook #33 will use to populate
//! `DatasetMeta.dimensions` / `.datatype` for NetCDF-4 files.

use super::Hdf5Probe;
use super::dataspace::{self, Dataspace};
use super::datatype::{self, Datatype};
use super::object_header::ObjectHeader;
use fieldglass_core::FieldglassError;
use fieldglass_core::array::LeftOutCause;
use fieldglass_core::bytes::ByteSource;
use std::sync::Arc;

const MSG_DATASPACE: u16 = 0x0001;
const MSG_DATATYPE: u16 = 0x0003;

/// The decoded shape and element type of a dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DatasetShape {
    /// The dataset's decoded shape.
    pub dataspace: Dataspace,
    /// The dataset's decoded element type.
    pub datatype: Datatype,
}

/// Describe the dataset whose object header is at `object_header_address`.
pub(crate) fn describe<S: ByteSource + ?Sized>(
    source: &S,
    object_header_address: u64,
    probe: &Hdf5Probe,
) -> Result<DatasetShape, FieldglassError> {
    describe_with_header(source, object_header_address, probe).map(|(shape, _)| shape)
}

/// [`describe`], with the object header it read, so a caller that wants
/// another of its messages (the listing's filter check, #1855) need not read
/// the header again: a source that gives no identity is not served from the
/// probe's memo, and would be walked twice.
pub(crate) fn describe_with_header<S: ByteSource + ?Sized>(
    source: &S,
    object_header_address: u64,
    probe: &Hdf5Probe,
) -> Result<(DatasetShape, Arc<ObjectHeader>), FieldglassError> {
    let header = probe.header(source, object_header_address)?;
    let body = |msg_type: u16, label: &str| {
        header
            .messages
            .iter()
            .find(|m| m.msg_type == msg_type)
            .map(|m| m.body.as_slice())
            .ok_or_else(|| FieldglassError::Parse(format!("dataset has no {label} message")))
    };

    let dataspace = dataspace::decode(body(MSG_DATASPACE, "dataspace")?, probe.length_size)?;
    let datatype = datatype::decode(body(MSG_DATATYPE, "datatype")?)?;
    let shape = DatasetShape {
        dataspace,
        datatype,
    };
    Ok((shape, header))
}

/// Why [`describe`] declined the dataset at `object_header_address` as
/// unimplemented, as a code, when what declined it is the datatype (#1129).
/// `refused` is the error `describe` returned.
///
/// The dataspace is decoded first, so a dataset whose dataspace and datatype
/// are both outside the subset was refused for its dataspace; the datatype's
/// own refusal must be the one `describe` returned for its code to apply.
/// Asked only of a dataset already declined, so the header is read again
/// here rather than every describe carrying the datatype's bytes out.
pub(crate) fn unsupported_cause<S: ByteSource + ?Sized>(
    source: &S,
    object_header_address: u64,
    probe: &Hdf5Probe,
    refused: &FieldglassError,
) -> Option<LeftOutCause> {
    let header = probe.header(source, object_header_address).ok()?;
    let message = header
        .messages
        .iter()
        .find(|m| m.msg_type == MSG_DATATYPE)?;
    let declined = datatype::decode(&message.body).err()?;
    if declined.to_string() != refused.to_string() {
        return None;
    }
    datatype::unsupported_cause(&message.body)
}
