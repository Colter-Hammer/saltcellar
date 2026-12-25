#!/usr/bin/env python3
"""The leak guard's fast search finds exactly what its terms' regexes find.

`find_terms` skips a plain term's regex when the term's first word isn't in the text. These tests
compare it with running every regex. Every term here is made up; never add one from the denylist.
Runs in `just leak-guard` and CI's leak-guard job. Standard library only, like the guard.
"""

from __future__ import annotations

import itertools
import re
import string
import sys
import unittest

from guard import Term, find_terms, fold

LINES = [
    "zorbly",
    "Quimsk Fintle",
    "kiskis",
    "MIXED sikk Ending",
    "7731",
    "zo.rb+ly",
    "-dashy",
    "zörbly",
    "\u0130zmo",
    "\u017fikk",
    "zo\u03c2",
    r"re:flom+\d{2}",
    r"re:(?<=x)grend",
]
TERMS = [Term(line, lineno) for lineno, line in enumerate(LINES, 1)]


def plain_search(text: str) -> list[tuple[str, int]]:
    """What the guard did before the filter: every term's regex over the whole text."""
    return [
        (term.label(match.group()), text.count("\n", 0, match.start()) + 1)
        for term in TERMS
        for match in term.regex.finditer(text)
    ]


class FastSearch(unittest.TestCase):
    def check(self, text: str, hits: int) -> None:
        expected = plain_search(text)
        self.assertEqual(len(expected), hits, ascii(text))
        self.assertEqual(find_terms(TERMS, text), expected, ascii(text))

    def test_mixed_case(self) -> None:
        self.check("a zorbly\nZORBLY zOrBlY\n\nmixed SIKK ending", 5)

    def test_words_split_by_any_whitespace(self) -> None:
        for space in [" ", "   ", "\t", "\n", "\r\n", " \n\t ", "\u00a0", "\u2003", "\u3000", "\x1c"]:
            self.check(f"x quimsk{space}FINTLE y", 1)
        self.check("quimskfintle quimsk-fintle quimsk, fintle", 0)

    def test_word_boundaries(self) -> None:
        self.check("(zorbly) _zorbly_ zorbly. é7731é", 4)
        self.check("azorbly zorblys 9zorbly zorbly9 77310 zorbl", 0)
        # The boundary is case-insensitive too, so these letters count as i, s and k.
        self.check("\u0131zorbly zorbly\u017f \u212azorbly", 0)
        # The first occurrence is no match, a later one is.
        self.check("zorblys zorbly", 1)

    def test_punctuation_is_literal(self) -> None:
        self.check("ZO.RB+LY zoxrbbly -Dashy", 2)

    def test_regex_lines_always_run(self) -> None:
        self.check("FLOMMM42 flom4 xGrend grend", 2)

    def test_letters_case_insensitive_matching_treats_as_equal(self) -> None:
        spellings = [["k", "K", "\u212a"], ["i", "I", "\u0130", "\u0131"], ["s", "S", "\u017f"]]
        for k, i, s in itertools.product(*spellings):
            self.check(f"é {k}{i}{s}{k}{i}{s} é", 1)
        self.check("ZÖRBLY izmo \u0131zmo \u0130ZMO sikk SI\u212aK", 6)

    def test_words_with_other_letters_always_run(self) -> None:
        # The two small sigmas match each other but each lowers to itself.
        for text, hits in [("zo\u03c3", 1), ("zo\u03c2", 1), ("ZO\u03a3", 1), ("zos", 0)]:
            self.check(text, hits)

    def test_letters_that_lower_to_more_than_one(self) -> None:
        self.check("\u0130 zorbly \u0130\u0130\nZORBLY ΑΣ ß ﬁ", 2)

    def test_every_character_an_ascii_one_matches_folds_to_it(self) -> None:
        """Fails if a Python version starts matching a letter that `fold` doesn't know."""
        every = "".join(map(chr, range(sys.maxunicode + 1)))
        for char in string.ascii_lowercase + string.digits + string.punctuation:
            for pattern in {char, char.upper()}:
                for match in re.findall(re.escape(pattern), every, re.IGNORECASE):
                    self.assertEqual(fold(match), char, f"U+{ord(match):04X}")

    def test_the_regex_is_skipped_when_the_first_word_is_missing(self) -> None:
        plain = Term("zorbly fintle", 1)
        self.assertFalse(plain.may_match(fold("fintle zorbl y")))
        self.assertTrue(plain.may_match(fold("ZORBLY")))
        self.assertTrue(Term("re:zorbly", 1).may_match(""))


if __name__ == "__main__":
    unittest.main()
