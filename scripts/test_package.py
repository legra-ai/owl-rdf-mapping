"""Test the distributable crate, independently of the unpublished XML harness."""
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import tomllib


def run(*arguments: str, cwd: Path, env: dict[str, str] | None = None) -> None:
    subprocess.run(arguments, cwd=cwd, env=env, check=True)


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        cwd=root,
    ))
    package = next(
        candidate for candidate in metadata["packages"]
        if Path(candidate["manifest_path"]).resolve() == root / "Cargo.toml"
    )
    name = f"{package['name']}-{package['version']}"
    run("cargo", "package", "--locked", "--package", package["name"], cwd=root)
    archive = Path(metadata["target_directory"]) / "package" / f"{name}.crate"
    expected = {f"{name}/{p.relative_to(root).as_posix()}" for p in (root / "tests").rglob("*.rs")}
    if not expected:
        raise RuntimeError("no mapper regression tests found")
    env = os.environ.copy()
    env["RUSTUP_TOOLCHAIN"] = tomllib.loads((root / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    with tarfile.open(archive) as bundle:
        members = set(bundle.getnames())
        if any(path.startswith(f"{name}/integration-tests/") for path in members):
            raise RuntimeError("the mapper package includes the unpublished integration crate")
        missing = expected - members
        if missing:
            raise RuntimeError(f"package omits mapper regressions: {sorted(missing)}")
        with tempfile.TemporaryDirectory(prefix="owl-rdf-package-") as temporary:
            bundle.extractall(temporary, filter="data")
            extracted = Path(temporary) / name
            # Reproducible archives have fixed mtimes. Reusing a target directory
            # across different archives with the same version can retain stale
            # compiler artifacts, so prove this exact archive in a fresh target.
            env["CARGO_TARGET_DIR"] = str(Path(temporary) / "target")
            run("cargo", "test", "--locked", "--all-targets", cwd=extracted, env=env)
            run("cargo", "test", "--locked", "--doc", cwd=extracted, env=env)


if __name__ == "__main__":
    main()
