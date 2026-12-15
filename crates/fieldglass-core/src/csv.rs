//! Functions that write a field as CSV.
//!
//! Two layouts, the two a viewer offers for export:
//!
//! - [`field_to_csv_matrix`] writes a grid of values: `nj` rows of `ni`
//!   comma-separated cells, in the grid's scan order, with no coordinates.
//! - [`field_to_csv_long`] writes a `lat,lon,value` table with a header row,
//!   one row per grid point, taking each point's position from a function
//!   you supply. A point with no position is skipped.
//!
//! A missing value is an empty cell in both layouts, so the gaps survive a
//! round trip. Numbers are written in the shortest form that reads back to
//! exactly the same `f64`, so parsing a cell with `str::parse::<f64>()` gives
//! back the stored value bit for bit.

use std::fmt::Write as _;

/// Serialize `values` (grid scan order, `i` fastest) as a 2-D matrix: `nj`
/// rows, each `ni` comma-separated cells. A missing point is an empty cell.
///
/// The shape is the caller's: the output has `nj` rows of `ni` cells whatever
/// `values` holds, a point past its end an empty cell, so it scales with
/// `ni · nj`, not with `values`. `fieldglass::field_csv` checks the two agree
/// before calling this (#913).
///
/// Under a [`cancel`](crate::cancel) flag that is set, it stops at the next
/// row and returns the rows before it; check the flag before using it
/// (#1527).
pub fn field_to_csv_matrix(values: &[Option<f64>], ni: usize, nj: usize) -> String {
    // Reserve up front (≈8 chars per cell plus its comma/newline) and format
    // each value straight into the buffer with `write!`, so a million-point
    // export doesn't churn a temporary `String` per cell or repeatedly double
    // and re-copy the output. The reservation counts only the cells `values`
    // can fill, so an oversized stated shape cannot ask for memory up front.
    let cells = ni.saturating_mul(nj).min(values.len());
    let mut out = String::with_capacity(cells.saturating_mul(9).saturating_add(nj.min(cells)));
    for j in 0..nj {
        // Once a row. A canceled export returns the rows before it; the
        // caller refuses them with `cancel::check` (#1527).
        if crate::cancel::is_canceled() {
            break;
        }
        for i in 0..ni {
            if i > 0 {
                out.push(',');
            }
            // Present value → its shortest round-trippable form; a missing or
            // out-of-range point leaves the cell empty.
            if let Some(Some(v)) = cell(values, ni, i, j) {
                let _ = write!(out, "{v}");
            }
        }
        out.push('\n');
    }
    out
}

/// The value at grid `(i, j)` of a row-major slice `ni` wide, or `None` past
/// its end. The index is taken in `u64` (#902): `values`, `ni` and `nj` are
/// the caller's, and `j·ni` can pass a 32-bit `usize`.
fn cell(values: &[Option<f64>], ni: usize, i: usize, j: usize) -> Option<&Option<f64>> {
    let k = (j as u64).checked_mul(ni as u64)?.checked_add(i as u64)?;
    values.get(usize::try_from(k).ok()?)
}

/// Serialize `values` as a long `lat,lon,value` table with a header row. `coords`
/// maps a grid index `(i, j)` to `(lat, lon)` in degrees; a point whose
/// coordinate is `None` (a malformed or unlocatable cell) is skipped, so every
/// emitted row carries a real location. A missing *value* still emits its row
/// with an empty value cell.
///
/// Under a [`cancel`](crate::cancel) flag that is set, it stops at the next
/// row and returns the rows before it; check the flag before using it
/// (#1527).
pub fn field_to_csv_long(
    values: &[Option<f64>],
    ni: usize,
    nj: usize,
    coords: impl Fn(usize, usize) -> Option<(f64, f64)>,
) -> String {
    // Reserve for the header plus ≈28 chars per row (lat, lon, value, commas,
    // newline) and format straight into the buffer with `write!` — no temporary
    // `String` per coordinate or value, no doubling reallocs.
    // Bounded by `values`, as the matrix writer's is.
    let cells = ni.saturating_mul(nj).min(values.len());
    let mut out = String::with_capacity(cells.saturating_mul(28).saturating_add(16));
    out.push_str("lat,lon,value\n");
    for j in 0..nj {
        // Once a row. A canceled export returns the rows before it; the
        // caller refuses them with `cancel::check` (#1527).
        if crate::cancel::is_canceled() {
            break;
        }
        for i in 0..ni {
            let Some((lat, lon)) = coords(i, j) else {
                continue;
            };
            let value = cell(values, ni, i, j).copied().flatten();
            let _ = write!(out, "{lat},{lon},");
            if let Some(v) = value {
                let _ = write!(out, "{v}");
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_cell(s: &str) -> Option<f64> {
        if s.is_empty() {
            None
        } else {
            Some(s.parse().expect("cell parses"))
        }
    }

    #[test]
    fn matrix_round_trips_including_missing() {
        // 3×2 grid with a missing hole at (i=1, j=0).
        let values = vec![
            Some(1.5),
            None,
            Some(3.25),
            Some(-4.0),
            Some(5.0),
            Some(6.125),
        ];
        let csv = field_to_csv_matrix(&values, 3, 2);
        assert_eq!(csv, "1.5,,3.25\n-4,5,6.125\n");

        // Round-trip: parse back cell by cell and compare to the input.
        let parsed: Vec<Option<f64>> = csv
            .lines()
            .flat_map(|line| line.split(',').map(parse_cell))
            .collect();
        assert_eq!(parsed, values);
    }

    #[test]
    fn long_round_trips_including_missing() {
        // 2×2 grid; (i=0, j=1) is missing.
        let values = vec![Some(10.0), Some(20.0), None, Some(40.0)];
        // A trivial forward map: lat = j, lon = i.
        let csv = field_to_csv_long(&values, 2, 2, |i, j| Some((j as f64, i as f64)));

        let mut lines = csv.lines();
        assert_eq!(lines.next(), Some("lat,lon,value"));
        let rows: Vec<(f64, f64, Option<f64>)> = lines
            .map(|line| {
                let mut c = line.split(',');
                let lat = c.next().unwrap().parse().unwrap();
                let lon = c.next().unwrap().parse().unwrap();
                let value = parse_cell(c.next().unwrap());
                (lat, lon, value)
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                (0.0, 0.0, Some(10.0)),
                (0.0, 1.0, Some(20.0)),
                (1.0, 0.0, None),
                (1.0, 1.0, Some(40.0)),
            ],
        );
    }

    #[test]
    fn long_skips_unlocatable_points() {
        // A point whose coordinate map returns None is dropped entirely.
        let values = vec![Some(1.0), Some(2.0)];
        let csv = field_to_csv_long(
            &values,
            2,
            1,
            |i, _| {
                if i == 0 { Some((0.0, 0.0)) } else { None }
            },
        );
        assert_eq!(csv, "lat,lon,value\n0,0,1\n");
    }

    #[test]
    fn matrix_empty_grid_is_empty() {
        assert_eq!(field_to_csv_matrix(&[], 0, 0), "");
    }
}
