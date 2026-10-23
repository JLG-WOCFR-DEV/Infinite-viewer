#!/usr/bin/env python3
"""Keep the source-contract validator aligned with the current worker protocol."""

import importlib.util
from pathlib import Path
import unittest


SCRIPT = Path(__file__).with_name("validate-media-fixtures.py")
SPEC = importlib.util.spec_from_file_location("validate_media_fixtures", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
validator = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(validator)
PROTOCOL = (SCRIPT.parent.parent / "crates/media-protocol/src/lib.rs").read_text()


class ProtocolContractTests(unittest.TestCase):
    def test_current_animation_export_contract_passes(self):
        validator.validate_protocol_contract(PROTOCOL)

    def test_previous_protocol_versions_are_rejected(self):
        for version in (4, 5, 6):
            with self.subTest(version=version), self.assertRaises(AssertionError):
                validator.validate_protocol_contract(
                    PROTOCOL.replace("PROTOCOL_VERSION: u32 = 7;", f"PROTOCOL_VERSION: u32 = {version};")
                )

    def test_current_version_without_animation_contract_is_rejected(self):
        with self.assertRaises(AssertionError):
            validator.validate_protocol_contract(PROTOCOL.replace("DecodeAnimation", "RemovedAnimation"))


if __name__ == "__main__":
    unittest.main()
