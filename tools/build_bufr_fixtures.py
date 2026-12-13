#!/usr/bin/env python3
"""Build the BUFR reader's fixtures and their eccodes oracles (#1994).

Real files, each pinned by the SHA-256 of what was downloaded:

  * `dwd_synop.bufr`: a whole DWD SYNOP bulletin file from DWD's open data
    server, seven edition 4 messages from German stations with the WMO
    abbreviated headings between them. Its messages use three DWD local
    descriptors (0 20 237 to 239), so the reader lists them with a refusal.
  * `dwd_temp.bufr`: one DWD radiosonde message (3 09 056), cut from a DWD
    TEMP bulletin file whose other messages come from other WMO members.
  * `ecmwf_tc_tracks.bufr`: a whole ECMWF tropical cyclone track file from the
    deterministic forecast, one uncompressed message per storm.
  * `ecmwf_tc_ensemble.bufr`: one compressed message of three subsets, cut
    from the ECMWF ensemble's track file.

DWD's and ECMWF's open data servers keep a file for a few days only, so the
URLs below stop working soon after the pins were taken. The committed
fixtures are the record; the pins say which bytes they are. Pass `--from DIR`
to build from copies kept under the URLs' file names.

Hand-built, written here byte by byte:

  * `edition3_structure.bufr`: an edition 3 message, with a section 2, whose
    descriptors exercise the expansion: a Table D sequence, a fixed
    replication, a delayed replication nesting a fixed one, a delayed
    repetition, and the operators 2 01, 2 02, 2 03, 2 05, 2 06 (before a
    local descriptor), 2 07 and 2 08. Section 4 holds zero bytes, so the
    message lists and expands but is no decode fixture.

The oracle for each, `<name>.eccodes.ref.json`, is read with the pinned
eccodes 2.34.1 command line tools: per message, the header keys
`bufr_dump -js` prints before the data (or `bufr_ls` for the hand-built
message, whose data `bufr_dump -js` can't decode), `offset`, `totalLength`
and `section2Present` from `bufr_ls`, and the expanded descriptors
`bufr_dump -d` prints.

Run from the repository root:

    python3 tools/build_bufr_fixtures.py [--from DIR]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "crates" / "fieldglass-bufr" / "tests" / "fixtures"
ECCODES_VERSION = "2.34.1"

DWD_SYNOP_URL = (
    "https://opendata.dwd.de/weather/weather_reports/synoptic/germany/"
    "Z__C_EDZW_20261211001700_bda01%2Csynop_bufr_GER_999999_999999__MW_052.bin"
)
DWD_SYNOP_SHA256 = "e8660eac174293b4caff665dbb29e29fa0257c93c3e97cc6eb89ea81fe93f158"

DWD_TEMP_URL = (
    "https://opendata.dwd.de/weather/weather_reports/radiosonde/bufr/"
    "Z__C_EDZW_20261211005805_bda01%2Ctemp_bufr_999999_999999__MW_333.bin"
)
DWD_TEMP_SHA256 = "0af96261155c91841c0f524422b9c5fbcc892e74c421bfb76a18769d842cbf66"
# The DWD message (center 78, station 10618) in that file.
DWD_TEMP_OFFSET = 357732

ECMWF_TRACKS_URL = (
    "https://data.ecmwf.int/forecasts/20261212/00z/ifs/0p25/oper/"
    "20261212000000-360h-oper-tf.bufr"
)
ECMWF_TRACKS_SHA256 = "5324b5c05387268bd24be94ddc379bcd4b857e228bf9fdb5cba71a3b9684907a"

ECMWF_ENSEMBLE_URL = (
    "https://data.ecmwf.int/forecasts/20261212/00z/ifs/0p25/enfo/"
    "20261212000000-360h-enfo-tf.bufr"
)
ECMWF_ENSEMBLE_SHA256 = "d8fe0cfa30ffbbb8710dd526d8788bb78b20dbf3fe629d2e7eaed8077815e59d"
# A compressed message of three subsets in that file.
ECMWF_ENSEMBLE_OFFSET = 348711


def fetch(url: str) -> bytes:
    """One of the four URLs above, each fetched by its own literal so a
    reader (and semgrep) sees which hosts the builder reaches."""
    if url == DWD_SYNOP_URL:
        with urllib.request.urlopen(DWD_SYNOP_URL) as response:
            return response.read()
    if url == DWD_TEMP_URL:
        with urllib.request.urlopen(DWD_TEMP_URL) as response:
            return response.read()
    if url == ECMWF_TRACKS_URL:
        with urllib.request.urlopen(ECMWF_TRACKS_URL) as response:
            return response.read()
    if url == ECMWF_ENSEMBLE_URL:
        with urllib.request.urlopen(ECMWF_ENSEMBLE_URL) as response:
            return response.read()
    raise SystemExit(f"no source {url}")


def download(url: str, sha256: str, from_dir: Path | None) -> bytes:
    if from_dir is not None:
        data = (from_dir / url.rsplit("/", 1)[1].replace("%2C", ",")).read_bytes()
    else:
        data = fetch(url)
    found = hashlib.sha256(data).hexdigest()
    if found != sha256:
        raise SystemExit(f"{url}: SHA-256 {found}, pinned {sha256}")
    return data


def one_message(data: bytes, offset: int) -> bytes:
    """The edition 3 or 4 message at `offset`, by its stated length."""
    if data[offset : offset + 4] != b"BUFR":
        raise SystemExit(f"no BUFR at {offset}")
    length = int.from_bytes(data[offset + 4 : offset + 7], "big")
    message = data[offset : offset + length]
    if message[-4:] != b"7777":
        raise SystemExit(f"the message at {offset} doesn't end in 7777")
    return message


def section(body: bytes, pad_even: bool = False) -> bytes:
    """A section: its three-octet length, then `body`, which starts with the
    section's fourth octet."""
    if pad_even and (3 + len(body)) % 2:
        body += b"\0"
    return (3 + len(body)).to_bytes(3, "big") + body


def descriptor(number: int) -> bytes:
    f, x, y = number // 100000, number // 1000 % 100, number % 1000
    return ((f << 14) | (x << 8) | y).to_bytes(2, "big")


# The hand-built message's descriptors, as section 3 lists them.
EDITION3_DESCRIPTORS = [
    301001,  # sequence: WMO block and station number
    102003, 7004, 12101,  # fixed: two descriptors, three times
    201130, 202129, 12101, 202000, 201000,  # width and scale changed
    207002, 10004, 207000,  # scale, reference and width together
    203014, 7004, 203255,  # a new reference value
    208010, 1015, 208000,  # character width
    205004,  # four characters, with no descriptor of their own
    206016, 63255,  # a local element, described by 2 06
    103000, 31001, 7004, 101003, 12101,  # delayed, nesting a fixed one
    101000, 31011, 12101,  # delayed repetition
    102000, 31002, 101070, 12101,  # delayed, of more than 63 once written out
]


def edition3_structure() -> bytes:
    section_1 = section(
        bytes(
            [
                0,  # master table
                0,  # sub-center
                98,  # center
                0,  # update sequence
                0x80,  # section 2 present
                2,  # data category: vertical soundings
                1,  # data subcategory
                12,  # master table version, read as 13
                0,  # local table version
                26, 12, 11, 6, 30,  # year of century, month, day, hour, minute
                0,  # reserved
            ]
        )
    )
    section_2 = section(b"\0" + b"local data")
    descriptors = b"".join(descriptor(d) for d in EDITION3_DESCRIPTORS)
    section_3 = section(b"\0" + (2).to_bytes(2, "big") + bytes([0x80]) + descriptors, pad_even=True)
    section_4 = section(b"\0" + bytes(32))
    body = section_1 + section_2 + section_3 + section_4 + b"7777"
    total = 8 + len(body)
    return b"BUFR" + total.to_bytes(3, "big") + bytes([3]) + body


def run(*args: str) -> str:
    out = subprocess.run(args, check=True, capture_output=True, text=True, encoding="utf-8")
    return out.stdout


def check_eccodes() -> None:
    version = run("codes_info", "-v").strip()
    if version != ECCODES_VERSION:
        raise SystemExit(f"eccodes {version} on the PATH; the oracle is pinned to {ECCODES_VERSION}")


# The keys `bufr_dump -js` prints before the data, which the oracle keeps.
HEADER_KEYS = [
    "edition",
    "masterTableNumber",
    "bufrHeaderCentre",
    "bufrHeaderSubCentre",
    "updateSequenceNumber",
    "dataCategory",
    "internationalDataSubCategory",
    "dataSubCategory",
    "masterTablesVersionNumber",
    "localTablesVersionNumber",
    "typicalYear",
    "typicalYearOfCentury",
    "typicalMonth",
    "typicalDay",
    "typicalHour",
    "typicalMinute",
    "typicalSecond",
    "numberOfSubsets",
    "observedData",
    "compressedData",
    "unexpandedDescriptors",
]


def header_from_dump(path: Path, count: int) -> dict:
    dumped = json.loads(run("bufr_dump", "-js", "-w", f"count={count}", str(path)))
    header = {}
    for item in dumped["messages"][0]:
        if isinstance(item, dict) and item.get("key") in HEADER_KEYS:
            header[item["key"]] = item["value"]
    return header


def header_from_ls(path: Path, count: int) -> dict:
    """The same keys from `bufr_ls`, for a message `bufr_dump -js` can't
    decode. Arrays aren't printed by `bufr_ls`; `bufr_dump -d` covers the
    expanded list and the unexpanded one is read with `bufr_filter`, over a
    file of one message (its `-w` doesn't select one here)."""
    if count != 1:
        raise SystemExit(f"{path}: a hand-built file holds one message")
    header = {}
    for key in HEADER_KEYS[:-1]:
        listed = json.loads(run("bufr_ls", "-j", "-p", key, "-w", f"count={count}", str(path)))
        value = listed["messages"][0][key]
        if value != "not_found":
            header[key] = value
    rules = path.with_suffix(".rules.tmp")
    rules.write_text('print "[unexpandedDescriptors!100000]";\n', encoding="utf-8")
    try:
        text = run("bufr_filter", str(rules), str(path))
    finally:
        rules.unlink()
    header["unexpandedDescriptors"] = [int(n) for n in text.split()]
    return header


def oracle(path: Path, decodable: bool) -> dict:
    listed = json.loads(run("bufr_ls", "-j", "-p", "offset,totalLength,section2Present", str(path)))
    messages = []
    for count, item in enumerate(listed["messages"], start=1):
        header = header_from_dump(path, count) if decodable else header_from_ls(path, count)
        expanded = run("bufr_dump", "-d", "-w", f"count={count}", str(path))
        codes = [int(line.split("\t")[0]) for line in expanded.splitlines() if re.match(r"^\d{6}\t", line)]
        messages.append(
            {
                "offset": item["offset"],
                "totalLength": item["totalLength"],
                "section2Present": item["section2Present"],
                "header": header,
                "expandedDescriptors": codes,
            }
        )
    return {"eccodes": ECCODES_VERSION, "messages": messages}


def write(name: str, data: bytes, decodable: bool = True) -> None:
    path = FIXTURES / name
    path.write_bytes(data)
    reference = oracle(path, decodable)
    (FIXTURES / f"{name}.eccodes.ref.json").write_text(
        json.dumps(reference, indent=1) + "\n", encoding="utf-8"
    )
    print(f"{name}: {len(data)} bytes, {len(reference['messages'])} messages")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--from", dest="from_dir", type=Path, help="read the downloads from this directory")
    args = parser.parse_args()
    check_eccodes()
    write("dwd_synop.bufr", download(DWD_SYNOP_URL, DWD_SYNOP_SHA256, args.from_dir))
    temp = download(DWD_TEMP_URL, DWD_TEMP_SHA256, args.from_dir)
    write("dwd_temp.bufr", one_message(temp, DWD_TEMP_OFFSET))
    write("ecmwf_tc_tracks.bufr", download(ECMWF_TRACKS_URL, ECMWF_TRACKS_SHA256, args.from_dir))
    ensemble = download(ECMWF_ENSEMBLE_URL, ECMWF_ENSEMBLE_SHA256, args.from_dir)
    write("ecmwf_tc_ensemble.bufr", one_message(ensemble, ECMWF_ENSEMBLE_OFFSET))
    write("edition3_structure.bufr", edition3_structure(), decodable=False)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
