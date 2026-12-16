"""Guard publication of the exact mapper revision that passed all checks."""
from pathlib import Path
import re
import tomllib
import unittest

ROOT = Path(__file__).resolve().parent.parent


def job(name: str) -> str:
    workflow = (ROOT / ".github/workflows/ci.yml").read_text()
    match = re.search(rf"(?ms)^  {re.escape(name)}:\n(.*?)(?=^  [a-z][a-z-]*:\n|\Z)", workflow)
    if match is None:
        raise AssertionError(f"active CI has no {name} job")
    return match[1]


class TestedReleasePolicy(unittest.TestCase):
    def test_mapper_is_publishable_with_cargo_version_authority(self):
        package = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
        self.assertIs(package.get("publish", True), True)
        self.assertEqual(package["name"], "owl-rdf-mapping")

    def test_initial_publish_does_not_release_the_scaffold_version(self):
        package = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
        self.assertNotEqual(package["version"], "0.0.0")

    def test_planning_and_preparation_use_the_standard_patch_writer(self):
        for name in ("plan", "prepare"):
            section = job(name)
            self.assertRegex(section, r"uses: legra-ai/github-actions/\.github/actions/prepare-cargo-release@[0-9a-f]{40}")
            self.assertIn("release-bump: patch", section)
        self.assertIn("plan-only: 'true'", job("plan"))
        prepare = job("prepare")
        self.assertIn("if: github.ref == 'refs/heads/main'", prepare)
        self.assertIn("github.ref != 'refs/heads/main' && github.token || steps.writer.outputs.token", prepare)

    def test_both_consumers_and_package_are_checked_at_the_prepared_revision(self):
        section = job("test")
        self.assertIn("ref: ${{ needs.prepare.outputs.revision }}", section)
        for check in (
            "cargo test --locked --all-targets",
            "cargo test --locked --doc",
            "cargo test --locked --manifest-path integration-tests/owl-xml/Cargo.toml",
            "uv run --locked --script integration-tests/owl-xml/property_chain.py",
            "python3 scripts/test_package.py",
            "python3 scripts/test_release_policy.py",
            "python3 scripts/test_grapharch_pages.py",
        ):
            self.assertIn(check, section)

    def test_transient_release_body_stays_outside_the_cargo_package(self):
        section = job("publish")
        self.assertIn("output-file: ${{ runner.temp }}/CHANGELOG_RELEASE.md", section)
        self.assertIn("body_path: ${{ runner.temp }}/CHANGELOG_RELEASE.md", section)

    def test_formatter_component_is_explicitly_installed(self):
        self.assertIn("components: clippy, rustfmt", job("test"))

    def test_publisher_is_gated_and_uses_the_tested_version_and_revision(self):
        section = job("publish")
        for gate in (
            "needs.prepare.outputs.release == 'true'",
            "needs.prepare.result == 'success'",
            "needs.test.result == 'success'",
            "needs: [prepare, test]",
        ):
            self.assertIn(gate, section)
        for action in ("tag-tested-release", "publish-tested-crate"):
            self.assertRegex(section, rf"uses: legra-ai/github-actions/\.github/actions/{action}@[0-9a-f]{{40}}")
        self.assertGreaterEqual(section.count("revision: ${{ needs.prepare.outputs.revision }}"), 3)
        self.assertGreaterEqual(section.count("version: ${{ needs.prepare.outputs.version }}"), 2)
        self.assertIn("crate: owl-rdf-mapping", section)
        self.assertIn("CARGO_REGISTRY_TOKEN: ${{ secrets.CRATES_IO_TOKEN }}", section)


if __name__ == "__main__":
    unittest.main()
