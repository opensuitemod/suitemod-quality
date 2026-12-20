"""Read UI candidates without repacking over the reviewer's files."""

import argparse
import base64
import hashlib
import json
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

# The installed CLI streams this script into an isolated Python process
# with the selected UI checkout as its working directory.
UI = (
    Path.cwd()
    if __file__ == "<stdin>"
    else Path(__file__).resolve().parents[2] / "suitemod-ui"
)
PACKAGES = ("admin", "guidance")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def metadata(root, name):
    package = root / "packages" / name
    manifest = json.loads((package / "package.json").read_bytes())
    require(manifest["name"] == "@suitemod/" + name, "Unexpected package name")
    version = manifest["version"]
    require(
        re.fullmatch(r"[0-9]+[.][0-9]+[.][0-9]+[-+.\w]*", version), "Invalid version"
    )
    return (
        package / "dist/release",
        f"suitemod-{name}-{version}.tgz",
        f"source-{version}.tar.gz",
    )


def sources(root, target):
    paths = (
        subprocess.check_output(
            ["git", "ls-files", "-co", "--exclude-standard", "-z"], cwd=root
        )
        .decode()
        .split("\0")
    )
    selected = set()
    for path in filter(None, paths):
        if (
            target != "ui"
            and path.startswith("packages/")
            and not path.startswith(f"packages/{target}/")
        ):
            continue
        file = root / path
        require(
            file.resolve().is_relative_to(root)
            and file.is_file()
            and not file.is_symlink(),
            f"Unexpected source path {path}",
        )
        selected.add(path)
    require("design/layouts.css" in selected, "Missing shared UI design")
    return selected


def verify_snapshot(root, source, target):
    # Never extract source archives. Compare each input with the local checkout.
    expected = sources(root, target).copy()
    with tarfile.open(source, "r:gz") as archive:
        for entry in archive:
            path = entry.name.removeprefix("suitemod-ui/")
            if (
                target != "ui"
                and path.startswith("packages/")
                and not path.startswith(f"packages/{target}/")
            ):
                continue
            require(
                entry.isfile() and path in expected,
                f"Unexpected source entry {entry.name}",
            )
            expected.remove(path)
            file = root / path
            require(
                (entry.mode & 0o111) == (file.stat().st_mode & 0o111),
                f"Executable permissions changed: {path}",
            )
            require(
                entry.size == file.stat().st_size
                and archive.extractfile(entry).read() == file.read_bytes(),
                f"Changed since packing: {path}",
            )
    require(not expected, f"Missing from source snapshot: {sorted(expected)}")


def verify_manifest(folder, expected):
    lines = (folder / "SHA256SUMS").read_text().splitlines()
    seen = set()
    for line in lines:
        checksum, name = line.split("  ", 1)
        require(
            name in expected and name not in seen, f"Unexpected checksum entry {name}"
        )
        file = folder / name
        require(
            not file.is_symlink() and digest(file) == checksum,
            f"Checksum mismatch for {name}",
        )
        seen.add(name)
    require(seen == expected, f"Missing checksums: {sorted(expected - seen)}")


def verify_lock(lockfile, archives):
    packages = json.loads(lockfile.read_bytes())["packages"]
    for name, archive in archives.items():
        entry = packages["node_modules/@suitemod/" + name]
        sri = base64.b64encode(hashlib.sha512(archive.read_bytes()).digest()).decode()
        require(
            not entry.get("link")
            and entry["resolved"].endswith(".tgz")
            and entry["integrity"] == "sha512-" + sri,
            f"{lockfile.name} does not use the reviewed {name} archive",
        )


def check(root, target):
    if target == "ui":
        archives = {}
        for name in PACKAGES:
            folder, tgz, _ = metadata(root, name)
            archives[name] = folder / tgz
        verify_lock(archives["admin"].parent / "platform-lock.json", archives)
        verify_lock(archives["guidance"].parent / "admin-lock.json", archives)
        return
    folder, tgz, source = metadata(root, target)
    extra = "platform-lock.json" if target == "admin" else "admin-lock.json"
    verify_manifest(
        folder,
        {
            tgz,
            source,
            extra,
            "audit.json",
            "consumer-lock.json",
            "dependencies.cdx.json",
        },
    )
    verify_snapshot(root, folder / source, target)
    verify_lock(folder / "consumer-lock.json", {target: folder / tgz})
    package = json.loads((root / "packages" / target / "package.json").read_bytes())
    component = json.loads((folder / "dependencies.cdx.json").read_bytes())["metadata"][
        "component"
    ]
    require(
        component["name"] == target and component["version"] == package["version"],
        "Dependency inventory is for a different package or version",
    )
    counts = json.loads((folder / "audit.json").read_bytes())["metadata"][
        "vulnerabilities"
    ]
    require(
        all(counts[severity] == 0 for severity in ("moderate", "high", "critical")),
        "Candidate audit needs review",
    )
    with tarfile.open(folder / tgz, "r:gz") as tar:
        for path in (
            "package.json",
            "README.md",
            "LICENSE",
            "lib/index.js",
            "lib/index.d.ts",
            "lib/style.css",
        ):
            require(tar.getmember("package/" + path).isfile(), f"Missing {path}")
        manifest = json.load(tar.extractfile("package/package.json"))
        for key in ("name", "version", "license", "exports"):
            require(manifest[key] == package[key], f"Manifest mismatch: {key}")
    print(tgz, digest(folder / tgz))


def copy_sources(root, stage, target):
    for path in sources(root, target):
        dest = stage / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        # npm packs the executable bit of CLI entry points.
        shutil.copy(root / path, dest)


def package_test(root, target, rebuild):
    # Run the package owner's browser harness only against trusted working
    # sources. Keep its npm pack output and generated locks in a temporary tree.
    with tempfile.TemporaryDirectory(prefix="quality-ui-") as temp:
        stage = Path(temp)
        copy_sources(root, stage, target)

        def npm(name, *args):
            subprocess.run(["npm", *args], cwd=stage / "packages" / name, check=True)

        chosen = "guidance" if target == "ui" else target
        flags = ["--browser"]
        if target == "ui":
            folder, tgz, _ = metadata(stage, "admin")
            npm("admin", "ci", "--ignore-scripts", "--no-audit", "--no-fund")
            npm("admin", "run", "build")
            folder.mkdir(parents=True, exist_ok=True)
            npm("admin", "pack", "--ignore-scripts", "--pack-destination", str(folder))
            if rebuild:
                require(
                    digest(folder / tgz) == digest(metadata(root, "admin")[0] / tgz),
                    f"Clean build differs from {tgz}",
                )
            flags.extend(["--admin", str(folder / tgz)])
        npm(chosen, "ci", "--ignore-scripts", "--no-audit", "--no-fund")
        npm(chosen, "run", "check:package", "--", *flags)
        if rebuild:
            folder, tgz, _ = metadata(root, chosen)
            packed = metadata(stage, chosen)[0] / tgz
            require(
                digest(packed) == digest(folder / tgz),
                f"Clean build differs from {tgz}",
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=(*PACKAGES, "ui"))
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--package", action="store_true")
    modes.add_argument("--rebuild", action="store_true")
    args = parser.parse_args()
    try:
        if args.package or args.rebuild:
            package_test(UI, args.target, args.rebuild)
        else:
            check(UI, args.target)
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        tarfile.TarError,
        subprocess.CalledProcessError,
    ) as exc:
        sys.exit(f"{args.target} verification failed: {exc}")


if __name__ == "__main__":
    main()
