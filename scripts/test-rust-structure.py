#!/usr/bin/env python3
"""Regression tests for the lexical Rust structure validator."""

from __future__ import annotations

import importlib.util
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("rust_structure", ROOT / "scripts" / "validate-rust-structure.py")
assert SPEC is not None and SPEC.loader is not None
validator = importlib.util.module_from_spec(SPEC)
sys.modules["rust_structure"] = validator
SPEC.loader.exec_module(validator)


def error_of(source: str) -> str | None:
    with tempfile.TemporaryDirectory() as scratch:
        validator.ROOT = Path(scratch)
        path = Path(scratch) / "sample.rs"
        path.write_text(source, encoding="utf-8")
        try:
            validator.scan(path)
        except validator.StructureError as error:
            return str(error)
    return None


# Quotes and delimiters inside a character literal are neither strings nor structure.
for literal in ["'\"'", "b'\"'", "'('", "'}'", "'\\''", "'\\\\'", "'\\u{1F600}'", "'é'"]:
    assert error_of(f"fn f() {{ let c = {literal}; }}\n") is None, literal
# Lifetimes and loop labels are not literals: the quote after them must not swallow code.
assert error_of("fn f<'a>(x: &'a str) -> &'a str { 'outer: loop { break 'outer; } x }\n") is None
assert error_of("impl<'a, 'b> T<'a, 'b> { fn f(&self) {} }\n") is None
assert error_of("fn f<'a>(x: &'a str) {\n") is not None, "a lifetime must not hide an unclosed brace"
# The defects the validator exists to catch still fail.
assert "unterminated string" in (error_of('fn f() { let s = "open; }\n') or "")
assert "unclosed" in (error_of("fn f() {\n") or "")

print("Rust structure validator regression test passed")
