#!/usr/bin/env python3
"""Generate the colormap anchor tables in fieldglass-core.

Writes ``crates/fieldglass-core/src/colormap_tables.rs`` — the RGB anchor
stops for every colormap the render panel offers. Run it after changing the
colormap set; do not hand-edit the generated file.

    python3 tools/gen_colormaps.py

Needs matplotlib (``pip install matplotlib``), the upstream for most tables
here, and cmocean at exactly ``CMOCEAN_VERSION`` (``pip install
cmocean==4.0.3``), the upstream for ``balance`` and ``phase``. The script
refuses another cmocean, so a regenerated table cannot drift with it. The
colormaps are *data*, not code, and each one's license is recorded in the
generated file's header and in each package's NOTICE:

  * viridis, plasma, cividis  — CC0 / public domain (matplotlib "new"
    colormaps, by Nathaniel J. Smith, Stefan van der Walt, Eric Firing, and
    for cividis Jamie R. Nunez, Christopher R. Anderton, Ryan S. Renslow).
  * coolwarm — ParaView's BSD license, Copyright 2000 Kitware Inc. (Kenneth
    Moreland's Smooth Cool Warm, first featured in ParaView).
  * turbo — Apache-2.0, Copyright 2019 Google LLC (Anton Mikhailov).
  * RdBu, BrBG — Apache-style license, Copyright Cynthia Brewer, Mark
    Harrower, and The Pennsylvania State University (ColorBrewer).
  * balance, phase — MIT, Copyright (c) 2015 Kristen M. Thyng (cmocean,
    https://github.com/matplotlib/cmocean). ``balance`` is diverging and
    ``phase`` cyclic: its two ends are the same color, so a direction of 359°
    sits beside one of 1° (#1972).
  * grayscale — trivial black-to-white ramp defined here, not derived.

The Apache-licensed sources require an attribution notice in end-user
documentation, ParaView's BSD license asks that a binary reproduce its
copyright notice, conditions and disclaimer, and cmocean's MIT license asks
that its notice be included in all copies. Those notices live in the
README's license section and in each package's NOTICE: the npm package's, the
extension's and this crate's own. A new colormap needs
an entry in ``crates/fieldglass-core/src/data_notices.rs``, whose tests fail
until it has one and every NOTICE file carries its credit.

Sampling. Each colormap is reduced to a handful of anchor stops that the Rust
side interpolates back up to a 256-entry LUT, matching how the original
hardcoded viridis table worked.

*viridis keeps the exact 11 anchors already committed*, sampled at the
upstream indices below, so the default render stays byte-for-byte what it was
before the registry existed. (The original module doc claimed indices 127 /
178 / 229 for three of them; the committed values are really 128 / 179 / 230,
which is what this script uses.) Everything else is sampled at ANCHORS_N stops,
which tracks the upstream curve more closely than 11 would.
"""

from __future__ import annotations

import sys
from pathlib import Path

try:
    import matplotlib
    import matplotlib.pyplot as plt
except ImportError:  # pragma: no cover - developer tooling
    sys.exit("matplotlib is required: pip install matplotlib")

# The cmocean release the `balance` and `phase` tables are sampled from.
# cmocean's own `__version__` attribute is stale in some releases (4.0.3 reports
# v3.0.3), so the installed distribution's metadata is what is checked.
CMOCEAN_VERSION = "4.0.3"

try:
    import cmocean.cm
except ImportError:  # pragma: no cover - developer tooling
    sys.exit(f"cmocean is required: pip install cmocean=={CMOCEAN_VERSION}")
from importlib.metadata import version as dist_version

if dist_version("cmocean") != CMOCEAN_VERSION:  # pragma: no cover - developer tooling
    sys.exit(
        f"cmocean {dist_version('cmocean')} is installed; the tables are pinned to "
        f"{CMOCEAN_VERSION}: pip install cmocean=={CMOCEAN_VERSION}"
    )

OUT = Path(__file__).resolve().parent.parent / "crates/fieldglass-core/src/colormap_tables.rs"

# The upstream indices the committed viridis anchors were sampled at. Pinned so
# the default colormap's output cannot drift.
VIRIDIS_INDICES = [0, 25, 51, 76, 102, 128, 153, 179, 204, 230, 255]

# Anchor count for every other colormap.
ANCHORS_N = 33

# (rust_const, id, label, kind, upstream name, license tag). An upstream name
# with a `cmocean.` prefix is read from cmocean, any other from matplotlib.
SPECS = [
    ("VIRIDIS", "viridis", "Viridis", "Sequential", "viridis", "CC0"),
    ("PLASMA", "plasma", "Plasma", "Sequential", "plasma", "CC0"),
    ("CIVIDIS", "cividis", "Cividis", "Sequential", "cividis", "CC0"),
    ("TURBO", "turbo", "Turbo", "Sequential", "turbo", "Apache-2.0 (Google LLC)"),
    ("GRAYSCALE", "grayscale", "Grayscale", "Sequential", None, "trivial ramp"),
    ("RD_BU", "rdbu", "Red–Blue", "Diverging", "RdBu", "Apache-style (ColorBrewer)"),
    ("BR_BG", "brbg", "Brown–Teal", "Diverging", "BrBG", "Apache-style (ColorBrewer)"),
    ("COOLWARM", "coolwarm", "Cool–Warm", "Diverging", "coolwarm", "BSD (ParaView, Kitware Inc.)"),
    ("BALANCE", "balance", "Balance", "Diverging", "cmocean.balance", "MIT (cmocean, Kristen M. Thyng)"),
    ("PHASE", "phase", "Phase", "Cyclic", "cmocean.phase", "MIT (cmocean, Kristen M. Thyng)"),
]


def upstream(name: str):
    """The upstream colormap `name` names: cmocean's for a `cmocean.` prefix,
    matplotlib's otherwise."""
    if name.startswith("cmocean."):
        return getattr(cmocean.cm, name.removeprefix("cmocean."))
    return plt.get_cmap(name)


def sample(name: str, n: int) -> list[list[float]]:
    """Sample `n` evenly spaced anchor stops from an upstream colormap."""
    cmap = upstream(name)
    return [[round(c, 6) for c in cmap(i / (n - 1))[:3]] for i in range(n)]


def viridis_anchors() -> list[list[float]]:
    """The committed viridis anchors, read back from the upstream 256-entry
    listed table at the indices they were originally sampled at."""
    colors = plt.get_cmap("viridis").colors
    return [[round(c, 6) for c in colors[i][:3]] for i in VIRIDIS_INDICES]


def grayscale_anchors() -> list[list[float]]:
    """Black to white. Defined here rather than sampled: it is not anyone's
    intellectual property and two stops interpolate exactly."""
    return [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]]


def fmt_table(const: str, anchors: list[list[float]]) -> str:
    rows = "\n".join(
        f"    [{r:.6f}, {g:.6f}, {b:.6f}]," for r, g, b in anchors
    )
    return f"const {const}: [[f64; 3]; {len(anchors)}] = [\n{rows}\n];\n"


def main() -> None:
    tables, entries = [], []
    for const, ident, label, kind, mpl_name, license_text in SPECS:
        if ident == "viridis":
            anchors = viridis_anchors()
        elif ident == "grayscale":
            anchors = grayscale_anchors()
        else:
            anchors = sample(mpl_name, ANCHORS_N)
        tables.append((const, anchors, license_text))
        entries.append(
            f'    Colormap {{\n'
            f'        name: Cow::Borrowed("{ident}"),\n'
            f'        label: Cow::Borrowed("{label}"),\n'
            f'        kind: ColormapKind::{kind},\n'
            f'        anchors: Cow::Borrowed(&{const}),\n'
            f'    }},'
        )

    header = f'''//! Colormap anchor tables — GENERATED by `tools/gen_colormaps.py`.
//!
//! Do not edit by hand: re-run the script instead. Each colormap is a list of
//! RGB anchor stops that [`crate::colormap::Colormap::lut`] interpolates up to
//! a 256-entry lookup table.
//!
//! `viridis` keeps the 11 anchors it has always had, so the default render is
//! byte-for-byte unchanged by the registry. The others carry {ANCHORS_N} anchors,
//! which follows the upstream curve more closely.
//!
//! Provenance and licenses of the color values (the data, not this file):
//!
//! - `viridis`, `plasma`, `cividis` — CC0 / public domain.
//!   viridis/plasma by Nathaniel J. Smith, Stefan van der Walt & Eric Firing;
//!   cividis by Jamie R. Nunez, Christopher R. Anderton & Ryan S. Renslow.
//! - `coolwarm` — Kenneth Moreland's Smooth Cool Warm, first featured in
//!   ParaView and covered by ParaView's BSD license, Copyright 2000 Kitware Inc.
//! - `turbo` — Apache-2.0, Copyright 2019 Google LLC (Anton Mikhailov).
//! - `rdbu`, `brbg` — Apache-style license, Copyright Cynthia Brewer, Mark
//!   Harrower and The Pennsylvania State University. Color specifications and
//!   designs developed by Cynthia Brewer (<https://colorbrewer2.org/>).
//! - `balance`, `phase` — MIT, Copyright (c) 2015 Kristen M. Thyng, from
//!   cmocean (<https://github.com/matplotlib/cmocean>) {CMOCEAN_VERSION}.
//!   `phase` is cyclic: its first and last anchors are the same color.
//! - `grayscale` — a plain black-to-white ramp, not derived from any source.
//!
//! The Apache-licensed sources ask for an attribution notice in end-user
//! documentation, ParaView's BSD license asks that a binary reproduce its
//! copyright notice, conditions and disclaimer, and cmocean's MIT license asks
//! that its notice travel with every copy. Those notices are in the
//! README's license section and in each package's `NOTICE`: the npm package's,
//! the extension's and this crate's own.
//! `data_notices.rs` lists every table's notice, and its tests fail until a
//! new colormap has an entry there.
//!
//! Generated against matplotlib {matplotlib.__version__} and cmocean {CMOCEAN_VERSION}.

use std::borrow::Cow;

use crate::colormap::{{Colormap, ColormapKind}};

/// Every colormap the renderer offers, in picker order. The first entry is the
/// default.
pub(crate) const COLORMAPS: &[Colormap] = &[
{chr(10).join(entries)}
];
'''

    body = "\n".join(
        f"/// `{const.lower()}` anchors — {license_text}.\n{fmt_table(const, anchors)}"
        for const, anchors, license_text in tables
    )
    OUT.write_text(header + "\n" + body, encoding="utf-8")
    print(f"wrote {OUT} ({len(SPECS)} colormaps)")


if __name__ == "__main__":
    main()
