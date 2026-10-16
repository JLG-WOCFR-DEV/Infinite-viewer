#!/usr/bin/env python3
"""Validate Cargo and npm workspace topology without invoking Cargo or npm install."""

from __future__ import annotations

import json
import re
import tomllib
from pathlib import Path
from typing import Any, Iterator

ROOT = Path(__file__).resolve().parents[1]
EXCLUDED_PARTS = {"target", "node_modules", ".git"}
DEPENDENCY_TABLES = {"dependencies", "dev-dependencies", "build-dependencies"}


def load_toml(path: Path) -> dict[str, Any]:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def cargo_members() -> tuple[list[str], dict[str, str]]:
    root_manifest = load_toml(ROOT / "Cargo.toml")
    workspace_package = root_manifest.get("workspace", {}).get("package", {})
    if workspace_package.get("publish") is not False:
        raise AssertionError("workspace crates must inherit publish=false")
    if workspace_package.get("license") != "MIT":
        raise AssertionError("workspace crates must use the selected MIT license")
    if not (ROOT / "LICENSE").is_file():
        raise AssertionError("the MIT license text must accompany the workspace")
    repository = workspace_package.get("repository")
    if repository != "https://github.com/JLG-WOCFR-DEV/Infinite-viewer":
        raise AssertionError(f"unexpected workspace repository: {repository!r}")
    members = root_manifest.get("workspace", {}).get("members", [])
    if not isinstance(members, list) or not members:
        raise AssertionError("Cargo workspace has no members")

    names: dict[str, str] = {}
    for raw_member in members:
        if not isinstance(raw_member, str):
            raise AssertionError(f"non-string Cargo member: {raw_member!r}")
        manifest = ROOT / raw_member / "Cargo.toml"
        if not manifest.is_file():
            raise AssertionError(f"Cargo workspace member is missing: {raw_member}")
        package_name = load_toml(manifest).get("package", {}).get("name")
        if not isinstance(package_name, str) or not package_name:
            raise AssertionError(f"Cargo package name is missing: {manifest.relative_to(ROOT)}")
        if package_name in names:
            raise AssertionError(
                f"duplicate Cargo package name {package_name}: {names[package_name]} and {raw_member}"
            )
        names[package_name] = raw_member
        package = load_toml(manifest).get("package", {})
        for inherited_field in ("license", "repository", "publish"):
            if package.get(inherited_field) != {"workspace": True}:
                raise AssertionError(
                    f"Cargo package must inherit {inherited_field}: {manifest.relative_to(ROOT)}"
                )

    discovered = {
        manifest.parent.relative_to(ROOT).as_posix()
        for base in (ROOT / "apps", ROOT / "crates")
        for manifest in base.rglob("Cargo.toml")
        if not EXCLUDED_PARTS.intersection(manifest.parts)
    }
    missing_members = sorted(discovered.difference(members))
    if missing_members:
        raise AssertionError(f"Cargo packages omitted from workspace: {missing_members}")
    return members, names


def dependency_tables(value: Any) -> Iterator[dict[str, Any]]:
    if not isinstance(value, dict):
        return
    for key, child in value.items():
        if key in DEPENDENCY_TABLES and isinstance(child, dict):
            yield child
        if isinstance(child, dict):
            yield from dependency_tables(child)


def validate_path_dependencies(members: list[str], package_names: dict[str, str]) -> int:
    checked = 0
    graph: dict[str, set[str]] = {name: set() for name in package_names}
    for member in members:
        manifest_path = ROOT / member / "Cargo.toml"
        manifest = load_toml(manifest_path)
        current_name = manifest.get("package", {}).get("name")
        if not isinstance(current_name, str):
            raise AssertionError(f"Cargo package name is missing: {manifest_path.relative_to(ROOT)}")
        for table in dependency_tables(manifest):
            for dependency_name, specification in table.items():
                if not isinstance(specification, dict) or "path" not in specification:
                    continue
                raw_path = specification["path"]
                if not isinstance(raw_path, str):
                    raise AssertionError(
                        f"non-string path dependency {dependency_name} in {manifest_path.relative_to(ROOT)}"
                    )
                target = (manifest_path.parent / raw_path).resolve()
                try:
                    target.relative_to(ROOT.resolve())
                except ValueError as error:
                    raise AssertionError(
                        f"path dependency escapes workspace: {manifest_path.relative_to(ROOT)} -> {raw_path}"
                    ) from error
                target_manifest = target / "Cargo.toml"
                if not target_manifest.is_file():
                    raise AssertionError(
                        f"missing path dependency manifest: {manifest_path.relative_to(ROOT)} -> {raw_path}"
                    )
                target_name = load_toml(target_manifest).get("package", {}).get("name")
                expected_name = specification.get("package", dependency_name)
                if target_name != expected_name:
                    raise AssertionError(
                        f"path dependency name mismatch in {manifest_path.relative_to(ROOT)}: "
                        f"{dependency_name} expects {expected_name}, target declares {target_name}"
                    )
                if target_name not in package_names:
                    raise AssertionError(
                        f"path dependency target is not a workspace package: {target_manifest.relative_to(ROOT)}"
                    )
                graph[current_name].add(target_name)
                checked += 1
    validate_acyclic(graph)
    return checked


def validate_acyclic(graph: dict[str, set[str]]) -> None:
    visiting: list[str] = []
    complete: set[str] = set()

    def visit(node: str) -> None:
        if node in complete:
            return
        if node in visiting:
            start = visiting.index(node)
            cycle = visiting[start:] + [node]
            raise AssertionError(f"Cargo path dependency cycle: {' -> '.join(cycle)}")
        visiting.append(node)
        for dependency in sorted(graph[node]):
            visit(dependency)
        visiting.pop()
        complete.add(node)

    for package in sorted(graph):
        visit(package)


def validate_npm_workspace() -> int:
    root_package = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))
    if root_package.get("license") != "MIT":
        raise AssertionError("the npm root must declare the selected MIT license")
    lock = json.loads((ROOT / "package-lock.json").read_text(encoding="utf-8"))
    if lock.get("packages", {}).get("", {}).get("license") != "MIT":
        raise AssertionError("the npm lockfile root must declare MIT")
    workspaces = root_package.get("workspaces", [])
    expected_workspaces = ["apps/*", "packages/*", "tests/*"]
    if workspaces != expected_workspaces:
        raise AssertionError(f"unexpected npm workspace globs: {workspaces!r}")

    packages: dict[str, Path] = {}
    for base_name in ("apps", "packages", "tests"):
        base = ROOT / base_name
        for manifest in sorted(base.glob("*/package.json")):
            payload = json.loads(manifest.read_text(encoding="utf-8"))
            name = payload.get("name")
            if not isinstance(name, str) or not name:
                raise AssertionError(f"npm package name is missing: {manifest.relative_to(ROOT)}")
            if name in packages:
                raise AssertionError(
                    f"duplicate npm package name {name}: {packages[name]} and {manifest.relative_to(ROOT)}"
                )
            if payload.get("license") != "MIT":
                raise AssertionError(f"npm package must declare MIT: {manifest.relative_to(ROOT)}")
            lock_key = manifest.parent.relative_to(ROOT).as_posix()
            if lock.get("packages", {}).get(lock_key, {}).get("license") != "MIT":
                raise AssertionError(f"npm lockfile must declare MIT for {lock_key}")
            packages[name] = manifest.relative_to(ROOT)
            if payload.get("private") is not True:
                raise AssertionError(f"npm workspace must be private: {manifest.relative_to(ROOT)}")
    return len(packages)


def validate_tauri_identity() -> None:
    config_path = ROOT / "apps/desktop/src-tauri/tauri.conf.json"
    config = json.loads(config_path.read_text(encoding="utf-8"))
    identifier = config.get("identifier")
    if not isinstance(identifier, str) or not re.fullmatch(
        r"[A-Za-z][A-Za-z0-9-]*(?:\.[A-Za-z0-9][A-Za-z0-9-]*){2,}", identifier
    ):
        raise AssertionError(f"invalid Tauri reverse-DNS identifier: {identifier!r}")
    if config.get("productName") != "Infinite Viewer":
        raise AssertionError("Tauri productName must expose the Infinite Viewer brand")
    if config.get("bundle", {}).get("active") is not False:
        raise AssertionError("Tauri bundle must remain disabled until packaging decisions are complete")


def main() -> None:
    members, names = cargo_members()
    path_dependencies = validate_path_dependencies(members, names)
    npm_packages = validate_npm_workspace()
    validate_tauri_identity()
    print(
        f"Workspace manifests validated: {len(members)} Cargo packages, {path_dependencies} path dependencies, "
        f"{npm_packages} npm packages; no missing members, duplicates or path escapes."
    )


if __name__ == "__main__":
    main()
