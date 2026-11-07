#!/usr/bin/env python3
"""Lexically validate Rust source structure when cargo/rustc are unavailable.

This is deliberately not presented as a compiler. It catches truncated files,
unbalanced delimiters, unterminated comments/strings, and missing Tauri command
registrations before the real Cargo checks run in CI.
"""

from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RUST_ROOTS = (ROOT / "apps", ROOT / "crates")
PAIRS = {"(": ")", "[": "]", "{": "}"}
CLOSERS = set(PAIRS.values())
# One character or escape between quotes. A lifetime or a label has no closing quote, so it does not match.
CHAR_LITERAL = re.compile(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'")


class StructureError(RuntimeError):
    pass


TOP_LEVEL_FN_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?"
    r"(?:(?:const|async|unsafe)\s+|extern\s+\"[^\"]+\"\s+)*"
    r"fn\s+([A-Za-z_][A-Za-z0-9_]*)\b"
)


def mask_non_code(source: str) -> str:
    """Replace comments and string contents while preserving code layout."""
    output: list[str] = []
    i = 0
    state = "normal"
    block_comment_depth = 0
    raw_hashes = 0

    while i < len(source):
        char = source[i]
        next_char = source[i + 1] if i + 1 < len(source) else ""

        if state == "line-comment":
            if char == "\n":
                output.append("\n")
                state = "normal"
            else:
                output.append(" ")
            i += 1
            continue

        if state == "block-comment":
            if char == "/" and next_char == "*":
                block_comment_depth += 1
                output.extend((" ", " "))
                i += 2
            elif char == "*" and next_char == "/":
                block_comment_depth -= 1
                output.extend((" ", " "))
                i += 2
                if block_comment_depth == 0:
                    state = "normal"
            else:
                output.append("\n" if char == "\n" else " ")
                i += 1
            continue

        if state == "string":
            if char == "\\":
                output.append(" ")
                if i + 1 < len(source):
                    output.append("\n" if source[i + 1] == "\n" else " ")
                i += 2
            elif char == '"':
                output.append(" ")
                state = "normal"
                i += 1
            else:
                output.append("\n" if char == "\n" else " ")
                i += 1
            continue

        if state == "raw-string":
            terminator = '"' + ("#" * raw_hashes)
            if source.startswith(terminator, i):
                output.extend(" " for _ in terminator)
                state = "normal"
                i += len(terminator)
            else:
                output.append("\n" if char == "\n" else " ")
                i += 1
            continue

        if char == "/" and next_char == "/":
            output.extend((" ", " "))
            state = "line-comment"
            i += 2
            continue
        if char == "/" and next_char == "*":
            output.extend((" ", " "))
            state = "block-comment"
            block_comment_depth = 1
            i += 2
            continue
        if char == '"':
            output.append(" ")
            state = "string"
            i += 1
            continue
        if char == "r":
            match = re.match(r'r(#{0,255})"', source[i:])
            if match:
                raw_hashes = len(match.group(1))
                output.extend(" " for _ in match.group(0))
                state = "raw-string"
                i += len(match.group(0))
                continue

        output.append(char)
        i += 1

    return "".join(output)


def validate_top_level_functions(path: Path, source: str) -> None:
    """Catch duplicate unguarded top-level functions in a single module."""
    masked = mask_non_code(source)
    depth = 0
    pending_attributes: list[str] = []
    functions: dict[str, list[tuple[int, bool]]] = {}

    for line_number, line in enumerate(masked.splitlines(), start=1):
        stripped = line.strip()
        if depth == 0 and stripped.startswith("#["):
            pending_attributes.append(stripped)
        elif depth == 0 and pending_attributes and not pending_attributes[-1].endswith("]"):
            pending_attributes[-1] += stripped
        elif depth == 0:
            match = TOP_LEVEL_FN_RE.match(line)
            if match:
                guarded = any(attribute.startswith("#[cfg") for attribute in pending_attributes)
                functions.setdefault(match.group(1), []).append((line_number, guarded))
                pending_attributes.clear()
            elif stripped and not stripped.startswith("//"):
                pending_attributes.clear()

        depth += line.count("{")
        depth -= line.count("}")

    for name, occurrences in functions.items():
        if len(occurrences) < 2:
            continue
        if all(guarded for _, guarded in occurrences):
            continue
        lines = ", ".join(str(line) for line, _ in occurrences)
        raise StructureError(
            f"{path.relative_to(ROOT)}: duplicate unguarded top-level function "
            f"{name!r} at lines {lines}"
        )


def scan(path: Path) -> None:
    source = path.read_text(encoding="utf-8")
    stack: list[tuple[str, int]] = []
    i = 0
    line = 1
    block_comment_depth = 0
    state = "normal"
    raw_hashes = 0

    while i < len(source):
        char = source[i]
        next_char = source[i + 1] if i + 1 < len(source) else ""
        if char == "\n":
            line += 1

        if state == "line-comment":
            if char == "\n":
                state = "normal"
            i += 1
            continue

        if state == "block-comment":
            if char == "/" and next_char == "*":
                block_comment_depth += 1
                i += 2
            elif char == "*" and next_char == "/":
                block_comment_depth -= 1
                i += 2
                if block_comment_depth == 0:
                    state = "normal"
            else:
                i += 1
            continue

        if state == "string":
            if char == "\\":
                i += 2
            elif char == '"':
                state = "normal"
                i += 1
            else:
                i += 1
            continue

        if state == "raw-string":
            terminator = '"' + ("#" * raw_hashes)
            if source.startswith(terminator, i):
                state = "normal"
                i += len(terminator)
            else:
                i += 1
            continue

        if char == "/" and next_char == "/":
            state = "line-comment"
            i += 2
            continue
        if char == "/" and next_char == "*":
            state = "block-comment"
            block_comment_depth = 1
            i += 2
            continue
        if char == '"':
            state = "string"
            i += 1
            continue
        if char == "r":
            match = re.match(r'r(#{0,255})"', source[i:])
            if match:
                raw_hashes = len(match.group(1))
                state = "raw-string"
                i += len(match.group(0))
                continue
        if char == "'":
            literal = CHAR_LITERAL.match(source, i)
            if literal:
                i = literal.end()
                continue

        if char in PAIRS:
            stack.append((char, line))
        elif char in CLOSERS:
            if not stack:
                raise StructureError(f"{path.relative_to(ROOT)}:{line}: unexpected {char}")
            opener, opener_line = stack.pop()
            if PAIRS[opener] != char:
                raise StructureError(
                    f"{path.relative_to(ROOT)}:{line}: {char} closes {opener} from line {opener_line}"
                )
        i += 1

    if state == "block-comment":
        raise StructureError(f"{path.relative_to(ROOT)}:{line}: unterminated block comment")
    if state in {"string", "raw-string"}:
        raise StructureError(f"{path.relative_to(ROOT)}:{line}: unterminated {state}")
    if stack:
        opener, opener_line = stack[-1]
        raise StructureError(
            f"{path.relative_to(ROOT)}:{opener_line}: unclosed {opener}"
        )

    validate_top_level_functions(path, source)


def validate_tauri_commands() -> None:
    lib_path = ROOT / "apps/desktop/src-tauri/src/lib.rs"
    source = lib_path.read_text(encoding="utf-8")
    # RunEvent::Opened is absent from Tauri's Windows/Linux enum.
    opened_guard = r'#\[cfg\(any\(target_os = "macos", target_os = "ios", target_os = "android"\)\)\]\s*if let tauri::RunEvent::Opened'
    if not re.search(opened_guard, source):
        raise StructureError("OS-open routing must retain Tauri's platform guard")
    expected = {
        "viewport_sync",
        "viewport_reset_camera",
        "viewport_replay_input",
        "viewport_apply_input",
        "viewport_benchmark_snapshot",
        "viewport_set_scene",
        "viewport_pick",
        "viewport_reveal_item",
        "viewport_visibility_snapshot",
        "viewport_displayed_preview",
        "viewport_accessibility_snapshot",
        "viewport_page_window",
        "viewport_ingest_preview",
        "viewport_load_cached_preview",
        "library_scan_folder",
        "library_scan_source",
        "library_source_scan_snapshot",
        "library_cancel_source_scan",
        "library_browse_page",
        "library_list_chosen_sources",
        "library_choose_catalog_sources",
        "library_choose_folders",
        "library_consume_source_intake",
        "library_capture_source_intent",
        "library_prepare_source_folders",
        "library_discard_folder_grant",
        "library_create_source_query",
        "library_read_source_query",
        "library_set_source_query_members",
        "library_browse_source_query",
        "library_update_classification",
        "library_update_classifications",
        "library_rotate_asset",
        "library_rotate_assets",
        "library_set_crop",
        "media_worker_status",
        "media_worker_poll_events",
        "media_worker_submit_preview",
        "media_worker_cancel",
        "media_worker_release_lease",
        "media_worker_restart",
    }
    missing = sorted(name for name in expected if name not in source)
    if missing:
        raise StructureError(f"Tauri command registration missing: {', '.join(missing)}")


def main() -> None:
    files = sorted(
        path
        for root in RUST_ROOTS
        for path in root.rglob("*.rs")
        if "target" not in path.parts
    )
    for path in files:
        scan(path)
    validate_tauri_commands()
    print(
        f"Rust lexical structure validated: {len(files)} files; "
        "delimiters, duplicate top-level functions and Tauri registrations passed "
        "(compiler still required)."
    )


if __name__ == "__main__":
    main()
