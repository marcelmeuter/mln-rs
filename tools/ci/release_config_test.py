"""Verify release-plz.toml stays aligned with publishable workspace crates."""

from __future__ import annotations

import pathlib
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
RELEASE_PLZ = ROOT / "release-plz.toml"
WORKSPACE_TOML = ROOT / "Cargo.toml"


def publishable_member_packages() -> set[str]:
    workspace = tomllib.loads(WORKSPACE_TOML.read_text())
    members = workspace["workspace"]["members"]
    packages: set[str] = set()
    for pattern in members:
        for member_dir in sorted(ROOT.glob(pattern)):
            manifest = member_dir / "Cargo.toml"
            if not manifest.is_file():
                continue
            data = tomllib.loads(manifest.read_text())
            pkg = data.get("package", {})
            if pkg.get("publish", True) is False:
                continue
            name = pkg.get("name")
            if name and name != "mln-rs":
                packages.add(name)
    return packages


class ReleaseConfigTest(unittest.TestCase):
    def test_changelog_include_matches_publishable_workspace_crates(self) -> None:
        config = tomllib.loads(RELEASE_PLZ.read_text())
        root_pkg = next(pkg for pkg in config["package"] if pkg["name"] == "mln-rs")
        included = set(root_pkg["changelog_include"])
        expected = publishable_member_packages()
        self.assertEqual(
            included,
            expected,
            f"release-plz.toml changelog_include drifted from publishable crates: "
            f"missing={sorted(expected - included)}, extra={sorted(included - expected)}",
        )


if __name__ == "__main__":
    unittest.main()
