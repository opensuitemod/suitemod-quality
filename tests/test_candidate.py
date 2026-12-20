import base64
import hashlib
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from scripts import candidate


class IntegrityTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.archive = self.root / "admin.tgz"
        self.archive.write_bytes(b"reviewed")

    def test_checksum_list_must_account_for_every_file_exactly_once(self):
        line = candidate.digest(self.archive) + "  admin.tgz\n"
        manifest = self.root / "SHA256SUMS"
        manifest.write_text(line)
        candidate.verify_manifest(self.root, {"admin.tgz"})
        for wrong in ("", line + line, line.replace("admin.tgz", "../admin.tgz")):
            manifest.write_text(wrong)
            with self.assertRaises(ValueError):
                candidate.verify_manifest(self.root, {"admin.tgz"})
        manifest.write_text(line)
        self.archive.write_bytes(b"rebuilt")
        with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
            candidate.verify_manifest(self.root, {"admin.tgz"})

    def test_lock_requires_an_archive_with_the_exact_digest(self):
        lock = self.root / "package-lock.json"
        package = {
            "resolved": "file:admin.tgz",
            "integrity": "sha512-"
            + base64.b64encode(
                hashlib.sha512(self.archive.read_bytes()).digest()
            ).decode(),
        }

        def verify():
            lock.write_text(
                json.dumps({"packages": {"node_modules/@suitemod/admin": package}})
            )
            candidate.verify_lock(lock, {"admin": self.archive})

        verify()
        package["link"] = True
        with self.assertRaises(ValueError):
            verify()
        del package["link"]
        self.archive.write_bytes(b"different")
        with self.assertRaises(ValueError):
            verify()

    @patch.object(candidate, "sources", return_value={"scripts/guide.mjs"})
    def test_stage_preserves_executable_cli(self, _sources):
        cli = self.root / "scripts/guide.mjs"
        cli.parent.mkdir()
        cli.write_text("#!/usr/bin/env node")
        cli.chmod(0o755)
        stage = self.root / "stage"
        candidate.copy_sources(self.root, stage, "guidance")
        self.assertEqual((stage / "scripts/guide.mjs").stat().st_mode & 0o111, 0o111)

    @patch.object(candidate, "sources", return_value={"example.tsx"})
    def test_snapshot_rejects_changed_and_missing_code(self, _sources):
        source = self.root / "example.tsx"
        source.write_text("v1")
        with tarfile.open(self.archive, "w:gz") as tar:
            member = tarfile.TarInfo("suitemod-ui/example.tsx")
            member.size = 2
            tar.addfile(member, io.BytesIO(b"v1"))
        candidate.verify_snapshot(self.root, self.archive, "admin")
        source.write_text("v2")
        with self.assertRaisesRegex(ValueError, "Changed"):
            candidate.verify_snapshot(self.root, self.archive, "admin")
        source.write_text("v1")
        _sources.return_value = {"example.tsx", "new.tsx"}
        with self.assertRaisesRegex(ValueError, "Missing"):
            candidate.verify_snapshot(self.root, self.archive, "admin")
