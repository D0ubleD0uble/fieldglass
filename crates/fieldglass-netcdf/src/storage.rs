//! How a variable is stored, and which bytes a read of it fetches (#2059).
//!
//! [`NetcdfReader::variable_storage`](crate::NetcdfReader::variable_storage)
//! describes a variable's storage: its maximum shape, with the unlimited axes
//! marked, how its data is laid out, and the filters its chunks pass through.
//! [`NetcdfReader::fetch_plan`](crate::NetcdfReader::fetch_plan) and
//! [`NetcdfReader::region_fetch_plan`](crate::NetcdfReader::region_fetch_plan)
//! give the byte ranges a read of the variable, or of a region of it, fetches,
//! so a host reading over a transport can fetch them first, or say what a read
//! will cost.

use fieldglass_core::bytes::ByteRange;

/// How a variable's data is laid out in the file.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StorageLayout {
    /// One unbroken run of elements: a NetCDF-4 contiguous dataset, or a
    /// classic variable with no unlimited dimension.
    Contiguous,
    /// Split into chunks of [`VariableStorage::chunk_shape`], each stored on
    /// its own and passed through [`VariableStorage::filters`]: a NetCDF-4
    /// chunked dataset.
    Chunked,
    /// Held inline in the dataset's object header: a NetCDF-4 compact
    /// dataset. A read of it fetches no data bytes.
    Compact,
    /// A classic record variable: one slab per record, each a record's size
    /// after the last, with the other record variables' slabs between them.
    Interleaved,
}

impl StorageLayout {
    /// The layout's name, as `ncdump -s` gives it in `_Storage`:
    /// `"contiguous"`, `"chunked"` or `"compact"`, and `"interleaved"` for a
    /// classic record variable.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Contiguous => "contiguous",
            Self::Chunked => "chunked",
            Self::Compact => "compact",
            Self::Interleaved => "interleaved",
        }
    }
}

/// One stage of a NetCDF-4 variable's filter pipeline.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hdf5Filter {
    id: u16,
    name: String,
    client_data: Vec<u32>,
}

impl Hdf5Filter {
    pub(crate) fn new(id: u16, name: String, client_data: Vec<u32>) -> Self {
        Self {
            id,
            name,
            client_data,
        }
    }

    /// The filter's HDF5 id: 1 deflate, 2 shuffle, 3 fletcher32, 4 szip, and
    /// the registered ids above 256, such as 32015 for Zstandard.
    #[must_use]
    pub fn id(&self) -> u16 {
        self.id
    }

    /// The filter's name: the HDF5 library's own for a predefined filter
    /// (`deflate`, `shuffle`, `fletcher32`, `szip`, `nbit`, `scaleoffset`),
    /// the short name in The HDF Group's registry of filter plugins for a
    /// registered one (`Zstandard`, `BZIP2`), and `filter <id>` for an id
    /// neither names. Not the free text a writer may store beside the id.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The filter's parameters, as the file stores them (`cd_values`): the
    /// compression level for deflate, the element size for shuffle.
    #[must_use]
    pub fn client_data(&self) -> &[u32] {
        &self.client_data
    }
}

/// How one variable is stored: its shapes, its layout and its filters.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableStorage {
    shape: Vec<u64>,
    max_shape: Vec<Option<u64>>,
    layout: StorageLayout,
    chunk_shape: Option<Vec<u64>>,
    filters: Vec<Hdf5Filter>,
}

impl VariableStorage {
    pub(crate) fn new(
        shape: Vec<u64>,
        max_shape: Vec<Option<u64>>,
        layout: StorageLayout,
        chunk_shape: Option<Vec<u64>>,
        filters: Vec<Hdf5Filter>,
    ) -> Self {
        Self {
            shape,
            max_shape,
            layout,
            chunk_shape,
            filters,
        }
    }

    /// The variable's current shape, in declared (C) order, as
    /// [`NetcdfReader::variable_shape`](crate::NetcdfReader::variable_shape)
    /// gives it. Empty for a scalar.
    #[must_use]
    pub fn shape(&self) -> &[u64] {
        &self.shape
    }

    /// The most each axis may grow to, one per axis of [`Self::shape`]:
    /// `None` for an unlimited axis, and otherwise the axis's fixed length. A
    /// classic file's record axis is its one unlimited axis. A NetCDF-4
    /// dataset that states no maximum is fixed at its current shape.
    #[must_use]
    pub fn max_shape(&self) -> &[Option<u64>] {
        &self.max_shape
    }

    /// How the data is laid out.
    #[must_use]
    pub fn layout(&self) -> StorageLayout {
        self.layout
    }

    /// The shape of one chunk, one edge per axis, for a
    /// [`StorageLayout::Chunked`] variable, and `None` for any other.
    #[must_use]
    pub fn chunk_shape(&self) -> Option<&[u64]> {
        self.chunk_shape.as_deref()
    }

    /// The filters each chunk passes through, in the order they ran on write;
    /// a read undoes them in reverse. Empty for a variable with none, and
    /// always for a classic file.
    #[must_use]
    pub fn filters(&self) -> &[Hdf5Filter] {
        &self.filters
    }
}

/// A NetCDF-4 dataset's storage, from the messages its header holds.
///
/// A dataspace with no maximum dimensions is fixed at its current shape, as
/// the HDF5 format specification says of one written without them.
pub(crate) fn hdf5_storage(
    dataspace: crate::hdf5::dataspace::Dataspace,
    layout: &crate::hdf5::layout::DataLayout,
    pipeline: crate::hdf5::filter::FilterPipeline,
) -> VariableStorage {
    use crate::hdf5::layout::DataLayout;
    let max_shape = if dataspace.max_dims.len() == dataspace.dims.len() {
        dataspace.max_dims
    } else {
        dataspace.dims.iter().copied().map(Some).collect()
    };
    let (layout, chunk_shape) = match layout {
        DataLayout::Compact { .. } => (StorageLayout::Compact, None),
        DataLayout::Contiguous { .. } => (StorageLayout::Contiguous, None),
        DataLayout::Chunked(chunked) => (
            StorageLayout::Chunked,
            Some(chunked.chunk_dims.iter().map(|&d| u64::from(d)).collect()),
        ),
    };
    let filters = pipeline
        .filters
        .into_iter()
        .map(|f| Hdf5Filter::new(f.id, crate::hdf5::filter::filter_name(f.id), f.client_data))
        .collect();
    VariableStorage::new(dataspace.dims, max_shape, layout, chunk_shape, filters)
}

/// The byte ranges a read fetches, in the order it fetches them.
///
/// What [`NetcdfReader::fetch_plan`](crate::NetcdfReader::fetch_plan) and
/// [`NetcdfReader::region_fetch_plan`](crate::NetcdfReader::region_fetch_plan)
/// return: the batch the read hands to
/// [`ByteSource::prefetch`](fieldglass_core::bytes::ByteSource::prefetch)
/// before it reads.
#[non_exhaustive]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchPlan {
    ranges: Vec<ByteRange>,
}

impl FetchPlan {
    pub(crate) fn new(ranges: Vec<ByteRange>) -> Self {
        Self { ranges }
    }

    /// The ranges, in the order the read fetches them.
    #[must_use]
    pub fn ranges(&self) -> &[ByteRange] {
        &self.ranges
    }

    /// The ranges, owned.
    #[must_use]
    pub fn into_ranges(self) -> Vec<ByteRange> {
        self.ranges
    }

    /// The bytes the ranges cover in all, saturating at `u64::MAX`.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.ranges
            .iter()
            .fold(0u64, |sum, range| sum.saturating_add(range.len))
    }

    /// Whether the read fetches nothing: a compact dataset, storage nothing
    /// was written to, or an empty region.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
}
