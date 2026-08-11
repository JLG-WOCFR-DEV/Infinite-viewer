#!/usr/bin/env python3
"""Validate machine-readable Atlas evidence against its committed JSON schemas."""

from __future__ import annotations

import json
from pathlib import Path

from jsonschema import Draft202012Validator, FormatChecker

ROOT = Path(__file__).resolve().parents[1]


def load(relative: str) -> object:
    return json.loads((ROOT / relative).read_text(encoding="utf-8"))


def validate(instance_path: str, schema_path: str) -> None:
    instance = load(instance_path)
    schema = load(schema_path)
    validator = Draft202012Validator(schema, format_checker=FormatChecker())
    errors = sorted(validator.iter_errors(instance), key=lambda error: list(error.absolute_path))
    assert not errors, "\n".join(
        f"{instance_path} at {list(error.absolute_path)}: {error.message}" for error in errors
    )


def main() -> None:
    Draft202012Validator.check_schema(load("schemas/media-corpus-manifest.schema.json"))
    Draft202012Validator.check_schema(load("benchmarks/file-type-report.schema.json"))
    validate("benchmarks/budgets.json", "benchmarks/budgets.schema.json")
    validate("benchmarks/fixtures/report-valid.json", "benchmarks/report.schema.json")
    for corpus_report in (
        "artifacts/benchmarks/corpus-load.json",
        "artifacts/benchmarks/corpus-decode.json",
    ):
        if (ROOT / corpus_report).exists():
            validate(corpus_report, "benchmarks/report.schema.json")

    file_type_report = "artifacts/benchmarks/file-type-r16-macos.json"
    if (ROOT / file_type_report).exists():
        validate(file_type_report, "benchmarks/file-type-report.schema.json")

    invalid = load("benchmarks/fixtures/report-valid.json")
    assert isinstance(invalid, dict)
    invalid["evidenceValid"] = "yes"
    schema = load("benchmarks/report.schema.json")
    assert list(Draft202012Validator(schema).iter_errors(invalid)), (
        "benchmark schema accepted invalid evidenceValid"
    )

    smoke_path = ROOT / "artifacts" / "smoke" / "core.json"
    if smoke_path.exists():
        validate("artifacts/smoke/core.json", "schemas/smoke-report.schema.json")
        smoke = load("artifacts/smoke/core.json")
        assert isinstance(smoke, dict)
        summary = smoke["summary"]
        assert isinstance(summary, dict)
        assert summary["pass"] + summary["fail"] + summary["skip"] == len(smoke["steps"])

    print(
        "JSON evidence validated: media corpus schema, benchmark budgets/report and available smoke evidence."
    )


if __name__ == "__main__":
    main()
