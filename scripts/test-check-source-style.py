#!/usr/bin/env python3
"""Boundary regression cases for the shared STD-12 layout checker and local R1 names check."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
SHARED_CHECKER = ROOT / "docs" / "standards" / "STD-12-source-style" / "checks" / "source_style.py"
NAMES_CHECKER = ROOT / "scripts" / "check-source-style.py"
SCRATCH = ROOT / ".orbit" / "tmp"


def clean_env():
    """Minimal environment so parent Git variables cannot redirect isolated fixtures."""
    keys = ("PATH", "HOME", "LANG", "LC_ALL", "TMPDIR")
    return {key: os.environ[key] for key in keys if key in os.environ}


def run_in_git_fixture(script, args, files):
    """Write `files` into a fresh Git repository and invoke `script` there."""
    SCRATCH.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=SCRATCH) as temp:
        repo = Path(temp)
        subprocess.run(
            ["git", "init", "-q"],
            cwd=repo,
            env=clean_env(),
            check=True,
            capture_output=True,
        )
        for rel, content in files.items():
            target = repo / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content, encoding="utf-8")
        return subprocess.run(
            [sys.executable, "-I", "-B", str(script), *args],
            cwd=repo,
            env=clean_env(),
            capture_output=True,
            text=True,
            check=False,
        )


def run_shared(source):
    return run_in_git_fixture(SHARED_CHECKER, [], {"fixture.rs": source})


def run_names(files):
    return run_in_git_fixture(NAMES_CHECKER, ["names"], files)


class SharedLayoutCheckerCases(unittest.TestCase):
    def test_mod_block(self):
        valid = [
            ("consecutive", "mod a;\nmod b;\nmod c;\n\nfn f() {}"),
            ("doc_and_cfg_test", "mod a;\n/// B\n#[cfg(test)]\nmod b;\n\nfn f() {}"),
            ("cfg_test_after_blank", "mod a;\nmod b;\n\n#[cfg(test)]\nmod tests;"),
            ("nested_block_comment", "mod a;\n/* B\n\n/* nested */\n\n*/\nmod b;"),
            ("multiline_cfg", 'mod a;\n#[cfg(\n    feature = "x"\n)]\nmod b;'),
            ("inline_mod_separates", "mod a;\n\nmod b {\n    fn f() {}\n}\n\nmod c;"),
            ("item_separates", "mod a;\n\nfn f() {}\n\nmod b;"),
        ]
        for label, source in valid:
            with self.subTest(case=label):
                result = run_shared(source)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertEqual(result.stderr, "")

        invalid = [
            ("detached_comment", "mod a;\n// detached\n\nmod b;", 4, "blank line inside a run of mod"),
            ("single_blank", "mod a;\n\nmod b;", 3, "blank line inside a run of mod"),
            ("double_blank", "mod a;\n\n\nmod b;", 4, "blank line inside a run of mod"),
            ("blank_before_doc", "mod a;\n\n/// B\nmod b;", 3, "blank line inside a run of mod"),
            ("fn_then_mod", "fn f() {}\nmod a;", 2, "no blank line before this mod block"),
            ("mod_then_fn", "mod a;\nfn f() {}", 2, "no blank line before this top-level item"),
            ("fn_comment_mod", "fn f() {}\n/* A\n\n*/\nmod a;", 2, "no blank line before this mod block"),
            ("mod_after_test_tail", "mod a;\n\n#[cfg(test)]\nmod tests;\n\nmod b;", 6, "ends the mod block"),
        ]
        for label, source, line, snippet in invalid:
            with self.subTest(case=label):
                result = run_shared(source)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(f"STD-12 §R12 fixture.rs:{line}:", result.stdout)
                self.assertIn(snippet, result.stdout)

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
        valid = [
            ("all_four_groups", good),
            (
                "all_unix_test_support_separated",
                'pub use crate::A;\n\n#[cfg(all(unix, feature = "test-support"))]\npub use crate::B;\n',
            ),
            (
                "any_test_or_test_support_separated",
                'pub use crate::A;\n\n#[cfg(any(test, feature = "test-support"))]\npub use crate::B;\n',
            ),
            (
                "not_test_support_joined",
                'pub use crate::A;\n#[cfg(not(feature = "test-support"))]\npub use crate::B;\n',
            ),
        ]
        for label, source in valid:
            with self.subTest(case=label):
                result = run_shared(source)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        invalid = [
            ("crate_before_std", "use crate::Thing;\n\nuse std::fmt;", 3),
            ("std_and_crate_joined", "use std::fmt;\nuse crate::Thing;", 2),
            (
                "test_support_before_pub",
                '#[cfg(feature = "test-support")]\npub use crate::A;\n\npub use crate::B;',
                4,
            ),
            ("outside_split", "use std::fmt;\n\nuse other::Thing;", 3),
            (
                "test_support_before_doc_mention",
                '#[cfg(feature = "test-support")]\npub use crate::A;\n\n'
                '/// feature = "test-support"\npub use crate::B;',
                4,
            ),
            ("crate_detached_std", "use crate::Thing;\n// detached\n\nuse std::fmt;", 4),
            (
                "all_unix_test_support_joined",
                'pub use crate::A;\n#[cfg(all(unix, feature = "test-support"))]\npub use crate::B;\n',
                2,
            ),
            (
                "not_test_support_separated",
                'pub use crate::A;\n\n#[cfg(not(feature = "test-support"))]\npub use crate::B;\n',
                3,
            ),
        ]
        for label, source, line in invalid:
            with self.subTest(case=label):
                result = run_shared(source)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(f"STD-12 §R27 fixture.rs:{line}:", result.stdout)

    def test_nested_impl(self):
        source = (
            "mod nested {\n"
            "    impl A {\n"
            "        fn a() {\n"
            "            if true {}\n"
            "        }\n"
            "        fn b() {}\n"
            "    }\n"
            "}"
        )
        result = run_shared(source)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(
            result.stdout.strip(),
            "STD-12 §R12 fixture.rs:6: no blank line before this member of an impl",
        )

    def test_r21_cfg_variants(self):
        cfg_pairs = (
            "#[cfg(unix)]\n"
            "struct X;\n\n"
            "#[cfg(unix)]\n"
            "impl X {}\n\n"
            "#[cfg(not(unix))]\n"
            "struct X;\n\n"
            "#[cfg(not(unix))]\n"
            "impl X {}\n"
        )
        result = run_shared(cfg_pairs)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

        separated = "struct X;\n\nfn helper() {}\n\nimpl X {}\n"
        result = run_shared(separated)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("STD-12 §R21 fixture.rs:5:", result.stdout)


class SingularNamesCheckerCases(unittest.TestCase):
    def test_accepts_singular_and_rejects_plural(self):
        cargo = '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2024"\n'
        good = run_names({"Cargo.toml": cargo, "src/lib.rs": "mod seat;\n", "src/seat.rs": ""})
        self.assertEqual(good.returncode, 0, good.stdout + good.stderr)
        self.assertIn("singular-names: ok (2 files)", good.stdout)

        bad_cases = [
            (
                "plural_mod_decl",
                {"Cargo.toml": cargo, "src/lib.rs": "mod seats;\n"},
                "src/lib.rs:1: R1: module `seats`: name it in the singular",
            ),
            (
                "plural_file",
                {"Cargo.toml": cargo, "src/seats.rs": ""},
                "src/seats.rs: R1: name it in the singular",
            ),
            (
                "plural_dir",
                {"Cargo.toml": cargo, "src/items/mod.rs": ""},
                "src/items/: R1: name it in the singular",
            ),
        ]
        for label, files, expected in bad_cases:
            with self.subTest(case=label):
                result = run_names(files)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(expected, result.stderr)

    def test_exemptions_remain_intact(self):
        cargo = '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2024"\n'
        files = {
            "pkg/Cargo.toml": cargo,
            "pkg/src/lib.rs": (
                "mod pass;\n"
                "mod status;\n"
                "mod seat;\n"
                "// mod comments;\n"
                'const TEXT: &str = "mod strings;";\n'
            ),
            "pkg/src/pass.rs": "",
            "pkg/src/status.rs": "",
            "pkg/src/seat.rs": "#[cfg(test)]\nmod tests;\n",
            "pkg/src/seat/tests/case.rs": "",
            "pkg/src/generated_items.rs": "// @generated\nmod items;\n",
            "pkg/tests/integration.rs": "",
            "pkg/examples/demo.rs": "",
            "pkg/benches/bench.rs": "",
            "outside/items.rs": "mod items;\n",
        }
        result = run_names(files)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_rejects_retired_style_mode(self):
        for args in ([], ["style"]):
            with self.subTest(args=args):
                result = run_in_git_fixture(NAMES_CHECKER, args, {"fixture.rs": ""})
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertIn("usage: check-source-style.py names", result.stderr)


if __name__ == "__main__":
    unittest.main()
