#!/usr/bin/env python3
"""Tests for `tools/rule_links.py`, with no network: links are answered by a
fake fetch, so each failure the checker names is shown failing.

    python3 -I tools/test_rule_links.py
"""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import rule_links  # noqa: E402


def table(*rules: dict) -> dict:
    return {"rules": list(rules)}


def rule(rid: str = "tiff.ifd.chain", refs: list[dict] | None = None, title: str = "t") -> dict:
    if refs is None:
        refs = [ref()]
    return {"id": rid, "title": title, "references": refs}


def ref(url: str = "https://example.org/spec.html#sec", edition: str = "1.0", label: str = "Spec") -> dict:
    return {"label": label, "edition": edition, "url": url}


class FakeFetch:
    """Answers each base URL from a map; records what it was asked."""

    def __init__(self, answers: dict[str, rule_links.Response]) -> None:
        self.answers = answers
        self.asked: list[str] = []

    def __call__(self, url: str, want_body: bool) -> rule_links.Response:
        self.asked.append(url)
        if url not in self.answers:
            raise OSError(f"unreachable: {url}")
        return self.answers[url]


PAGE = rule_links.Response(200, "text/html; charset=utf-8", b'<h2 id="sec">Section</h2>')


class TableTests(unittest.TestCase):
    def test_a_good_table_passes(self) -> None:
        self.assertEqual(rule_links.table_problems(table(rule())), [])

    def test_an_empty_table_fails(self) -> None:
        self.assertTrue(rule_links.table_problems(table()))
        self.assertTrue(rule_links.table_problems({}))

    def test_an_id_listed_twice_fails(self) -> None:
        problems = rule_links.table_problems(table(rule(), rule()))
        self.assertTrue(any("listed twice" in p for p in problems), problems)

    def test_a_rule_without_a_reference_fails(self) -> None:
        problems = rule_links.table_problems(table(rule(refs=[])))
        self.assertTrue(any("no reference" in p for p in problems), problems)

    def test_a_reference_without_an_edition_fails(self) -> None:
        problems = rule_links.table_problems(table(rule(refs=[ref(edition=" ")])))
        self.assertTrue(any("no edition" in p for p in problems), problems)

    def test_a_reference_without_a_label_fails(self) -> None:
        problems = rule_links.table_problems(table(rule(refs=[ref(label="")])))
        self.assertTrue(any("no label" in p for p in problems), problems)

    def test_a_plain_http_link_fails(self) -> None:
        problems = rule_links.table_problems(table(rule(refs=[ref(url="http://example.org/")])))
        self.assertTrue(any("not an https link" in p for p in problems), problems)

    def test_a_rule_without_a_title_fails(self) -> None:
        problems = rule_links.table_problems(table(rule(title="")))
        self.assertTrue(any("no title" in p for p in problems), problems)


class LinkTests(unittest.TestCase):
    def test_a_resolving_link_with_its_anchor_passes(self) -> None:
        fake = FakeFetch({"https://example.org/spec.html": PAGE})
        self.assertEqual(rule_links.link_problems(table(rule()), fake), [])

    def test_a_link_shared_by_two_rules_is_fetched_once(self) -> None:
        fake = FakeFetch({"https://example.org/spec.html": PAGE})
        rule_links.link_problems(table(rule("a.b"), rule("a.c")), fake)
        self.assertEqual(fake.asked, ["https://example.org/spec.html"])

    def test_an_error_status_fails_and_names_the_rule(self) -> None:
        fake = FakeFetch({"https://example.org/spec.html": rule_links.Response(404)})
        problems = rule_links.link_problems(table(rule()), fake)
        self.assertEqual(len(problems), 1)
        self.assertIn("HTTP 404", problems[0])
        self.assertIn("tiff.ifd.chain", problems[0])

    def test_an_unreachable_host_fails(self) -> None:
        problems = rule_links.link_problems(table(rule()), FakeFetch({}))
        self.assertTrue(problems and "unreachable" in problems[0], problems)

    def test_a_missing_anchor_fails(self) -> None:
        page = rule_links.Response(200, "text/html", b'<h2 id="other">x</h2>')
        fake = FakeFetch({"https://example.org/spec.html": page})
        problems = rule_links.link_problems(table(rule()), fake)
        self.assertTrue(problems and "no anchor #sec" in problems[0], problems)

    def test_a_pdf_page_fragment_is_not_looked_for(self) -> None:
        pdf = rule_links.Response(200, "application/pdf")
        fake = FakeFetch({"https://example.org/spec.pdf": pdf})
        t = table(rule(refs=[ref(url="https://example.org/spec.pdf#page=14")]))
        self.assertEqual(rule_links.link_problems(t, fake), [])

    def test_a_redirect_off_https_is_reported(self) -> None:
        fake = FakeFetch({"https://example.org/spec.html": rule_links.Response(0, body=b"not an https URL: http://x/")})
        problems = rule_links.link_problems(table(rule()), fake)
        self.assertTrue(problems and "not an https URL" in problems[0], problems)


class MainTests(unittest.TestCase):
    def test_a_body_is_read_only_up_to_the_cap(self) -> None:
        import io

        body = io.BytesIO(b"x" * 100)
        self.assertEqual(rule_links.read_capped(body, cap=10), b"x" * 10)
        self.assertEqual(body.tell(), 10)

    def test_the_recorded_table_passes_offline(self) -> None:
        self.assertEqual(rule_links.main(["--offline"]), 0)

    def test_a_broken_table_fails_offline(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "rules.json"
            path.write_text(json.dumps(table(rule(refs=[ref(edition="")]))), encoding="utf-8")
            self.assertEqual(rule_links.main(["--offline", "--table", str(path)]), 1)


if __name__ == "__main__":
    unittest.main()
