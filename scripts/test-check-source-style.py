#!/usr/bin/env python3
"""Regression cases for the source-style checker."""

import importlib.util
from pathlib import Path
import unittest
import sys

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("style", Path(__file__).with_name("check-source-style.py"))
style = importlib.util.module_from_spec(spec)
spec.loader.exec_module(style)


def violations(source):
    lines, _ = style.lex(source)
    found = []
    def report(path, row, rule, message):
        found.append((path, row, rule, message))
    style.check_blank_lines("fixture.rs", lines, report)
    style.check_import_order("fixture.rs", lines, 0, len(lines), 0, report)
    return found


class SourceStyleCases(unittest.TestCase):
    def test_mod_block(self):
        # STD-12@11 R12: a run of `mod x;` declarations takes no blank line.
        self.assertEqual(violations("mod a;\nmod b;\nmod c;\n\nfn f() {}"), [])
        self.assertEqual(violations("mod a;\n/// B\n#[cfg(test)]\nmod b;\n\nfn f() {}"), [])
        self.assertEqual(violations("mod a;\nmod b;\n\n#[cfg(test)]\nmod tests;"), [])
        self.assertEqual(violations("mod a;\n/* B\n\n/* nested */\n\n*/\nmod b;"), [])
        self.assertEqual(violations('mod a;\n#[cfg(\n    feature = "x"\n)]\nmod b;'), [])
        self.assertEqual(
            violations("mod a;\n// detached\n\nmod b;"),
            [("fixture.rs", 4, "R12", "blank line inside a run of mod declarations")],
        )
        for source in ("mod a;\n\nmod b;", "mod a;\n\n\nmod b;", "mod a;\n\n/// B\nmod b;"):
            result = violations(source)
            self.assertTrue(any(x[2] == "R12" and "run of mod" in x[3] for x in result), result)
        # An inline module or another item ends the run.
        self.assertEqual(violations("mod a;\n\nmod b {\n    fn f() {}\n}\n\nmod c;"), [])
        self.assertEqual(violations("mod a;\n\nfn f() {}\n\nmod b;"), [])
        for source in ("fn f() {}\nmod a;", "mod a;\nfn f() {}", "fn f() {}\n/* A\n\n*/\nmod a;"):
            self.assertTrue(any(x[2] == "R12" for x in violations(source)))

    def test_use_groups(self):
        good = '''mod child;

use std::fmt;
use other::Thing;

#[cfg(test)]
use crate::Thing;
use child::Thing;

/// public API
#[doc = r#"Example: cfg(feature = "test-support")"#]
pub(crate) use child::Other;

#[cfg(feature = "test-support")]
pub use child::Helper;
'''
        self.assertEqual(violations(good), [])
        for source in (
            "use crate::Thing;\n\nuse std::fmt;",
            "use std::fmt;\nuse crate::Thing;",
            '#[cfg(feature = "test-support")]\npub use crate::A;\n\npub use crate::B;',
            "use std::fmt;\n\nuse other::Thing;",
            '#[cfg(feature = "test-support")]\npub use crate::A;\n\n'
            '/// feature = "test-support"\npub use crate::B;',
        ):
            result = violations(source)
            self.assertTrue(any(x[2] == "R27" and x[0] == "fixture.rs" and x[1] > 0 for x in result), result)
        self.assertEqual(
            violations("use crate::Thing;\n// detached\n\nuse std::fmt;"),
            [("fixture.rs", 4, "R27", "use groups are out of order"),
             ("fixture.rs", 4, "R27", "missing blank line between use groups")],
        )

    def test_nested_impl(self):
        source = "mod nested {\n    impl A {\n        fn a() {\n            if true {}\n        }\n        fn b() {}\n    }\n}"
        self.assertEqual(
            violations(source),
            [("fixture.rs", 6, "R12", "no blank line before this member of an impl")],
        )


if __name__ == "__main__":
    unittest.main()
