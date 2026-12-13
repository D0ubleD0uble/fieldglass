//! The WMO BUFR tables, for reading BUFR (WMO FM 94) observations.
//!
//! A BUFR message can't be read without tables. Its section 3 lists
//! descriptors, and each one means something only through a table: Table B
//! gives an element's name, unit, scale, reference value and width in bits,
//! Table D expands a sequence into other descriptors, and Table C lists the
//! operators that change how later elements are read. The code and flag
//! tables say what a coded value means.
//!
//! This crate holds those tables, generated from the WMO's own
//! machine-readable release, and the lookups over them, in [`tables`]. A
//! message names the master table version it was encoded with, and a few
//! entries changed over the years, so every Table B and Table D lookup takes
//! that version. The reader that uses them is still to come (#1994 in the
//! Fieldglass repository).
//!
//! # Features
//!
//! - `wmo-tables` (default): Tables B, C and D.
//! - `code-tables` (default): the code and flag tables, which are larger and
//!   which a decoder doesn't need to read values.
//!
//! Both are on by default, so a plain dependency has every table. A host
//! that counts bytes, such as a wasm build, takes the crate with
//! `default-features = false` and names the features it wants: the code and
//! flag tables add about 300 KB to an optimized wasm module.
//!
//! # Sources
//!
//! The latest tables, and the older definitions from master table version 31
//! on, come from the WMO's `wmo-im/BUFR4` repository (MIT). The older
//! definitions of versions 2 to 30 come from the copies in eccodes'
//! definitions (Apache-2.0), since the WMO repository starts at version 31.
//! The `NOTICE` file carries both licenses.

mod descriptor;
pub mod tables;

pub use descriptor::Descriptor;
