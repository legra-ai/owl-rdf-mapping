"""Guard publication of the exact mapper revision that passed all checks."""
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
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

    def test_release_bump_preserves_locked_integration_resolution(self):
        integration = Path("integration-tests/owl-xml")
        with tempfile.TemporaryDirectory(prefix="owl-mapper-release-bump-") as temporary:
            root = Path(temporary)
            for path in (
                Path("Cargo.toml"),
                Path("Cargo.lock"),
                Path("rust-toolchain.toml"),
                integration / "Cargo.toml",
                integration / "Cargo.lock",
            ):
                source = ROOT / path
                if source.exists():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(source, target)
            for package in (root, root / integration):
                (package / "src").mkdir()
                (package / "src/lib.rs").touch()

            manifest = root / "Cargo.toml"
            original = manifest.read_text()
            package = tomllib.loads(original)["package"]
            name = package["name"]
            version = package["version"]
            prefix, patch = version.rsplit(".", 1)
            next_version = f"{prefix}.{int(patch) + 1}"
            manifest.write_text(original.replace(
                f'version = "{version}"', f'version = "{next_version}"', 1,
            ))

            lock = root / "Cargo.lock"
            expected = tomllib.loads(lock.read_text())
            mapper, = (p for p in expected["package"] if p["name"] == name and "source" not in p)
            mapper["version"] = next_version
            # The pinned release tool updates the root workspace lock after
            # writing the package version. Integration must resolve against it.
            subprocess.run(["cargo", "update", "--workspace", "--offline"], cwd=root, check=True)
            self.assertEqual(tomllib.loads(lock.read_text()), expected)
            toolchain = subprocess.check_output(["rustc", "-vV"], cwd=root, text=True)
            host = next(line.removeprefix("host: ") for line in toolchain.splitlines()
                        if line.startswith("host: "))
            subprocess.run([
                "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
                "--filter-platform", host, "--manifest-path", str(integration / "Cargo.toml"),
            ], cwd=root, check=True, stdout=subprocess.DEVNULL)
            self.assertFalse((root / integration / "Cargo.lock").exists())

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
