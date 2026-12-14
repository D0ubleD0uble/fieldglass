//! A file's groups, each with its own attributes (#2059).
//!
//! NetCDF-4 nests groups, as HDF5 does, and each group carries attributes of
//! its own. The [`DatasetView`](crate::DatasetView) flattens a file into one
//! root group, naming a nested variable by its path, and holds only the
//! root's attributes. [`NetcdfReader::groups`](crate::NetcdfReader::groups)
//! lists every group with its full path and attributes, so a caller of this
//! crate alone can read a sub-group's metadata. A classic file has one root
//! group, whose attributes are its global attributes.

use fieldglass_core::array::{Attribute, UnreadAttributeNames};

/// One group of a NetCDF file: its full path and its own attributes.
///
/// The path is netCDF's: `/` for the root, `/PRODUCT` for a group in it,
/// `/PRODUCT/SUPPORT_DATA` below that, as netCDF4-python's `Group.path`
/// spells it. A variable in the group is named by the same path in the
/// view, `/PRODUCT/latitude`.
///
/// The attributes are in core's model, as the view holds the root's, with
/// the NetCDF-4 machinery attributes (`_NCProperties` and the
/// dimension-scale ones) hidden, as `ncdump -h` hides them.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct NetcdfGroup {
    path: String,
    attributes: Vec<Attribute>,
    not_read: Option<(String, UnreadAttributeNames)>,
}

impl NetcdfGroup {
    pub(crate) fn new(
        path: String,
        attributes: Vec<Attribute>,
        not_read: Option<(String, UnreadAttributeNames)>,
    ) -> Self {
        Self {
            path,
            attributes,
            not_read,
        }
    }

    /// The group's full path: `/` for the root, `/PRODUCT/SUPPORT_DATA` for a
    /// nested group.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The group's own name, the last segment of its path: `SUPPORT_DATA`
    /// for `/PRODUCT/SUPPORT_DATA`, and `/` for the root, as netCDF4-python
    /// names it.
    #[must_use]
    pub fn name(&self) -> &str {
        match self.path.rsplit_once('/') {
            Some((_, last)) if !last.is_empty() => last,
            _ => &self.path,
        }
    }

    /// Whether this is the root group, whose attributes are the file's
    /// global attributes.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.path == "/"
    }

    /// The group's attributes, sorted by name for a NetCDF-4 file and in
    /// declared order for a classic one. For the root these are the view's
    /// [`global_attrs`](crate::DatasetView::global_attrs).
    #[must_use]
    pub fn attributes(&self) -> &[Attribute] {
        &self.attributes
    }

    /// Why some of the group's attributes were not read, or `None` when every
    /// one was: string text past the listing's budget, or a damaged record of
    /// it. The group is listed with the rest. For the root this is
    /// [`AttributesNotRead::global`](crate::AttributesNotRead::global).
    /// Always `None` for a classic file, whose header holds every attribute
    /// whole.
    #[must_use]
    pub fn attributes_not_read(&self) -> Option<&str> {
        self.not_read.as_ref().map(|(note, _)| note.as_str())
    }

    /// Which of the group's attributes were not read, by name: those left
    /// out, those kept only as their first element, and a count of those
    /// whose names were not read. `Some` exactly when
    /// [`Self::attributes_not_read`] is.
    #[must_use]
    pub fn unread_attribute_names(&self) -> Option<&UnreadAttributeNames> {
        self.not_read.as_ref().map(|(_, names)| names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_the_last_segment_and_the_root_is_slash() {
        let group = |path: &str| NetcdfGroup::new(path.to_string(), Vec::new(), None);
        assert_eq!(group("/").name(), "/");
        assert!(group("/").is_root());
        assert_eq!(group("/PRODUCT").name(), "PRODUCT");
        assert!(!group("/PRODUCT").is_root());
        assert_eq!(group("/PRODUCT/SUPPORT_DATA").name(), "SUPPORT_DATA");
    }
}
