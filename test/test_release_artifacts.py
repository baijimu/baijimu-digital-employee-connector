import importlib.util
import hashlib
import json
import os
from pathlib import Path
import sys
import subprocess
import tempfile
import unittest
import zipfile
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools/release"))
from artifact_contract import TARGETS, validate_artifacts
from preflight import PUBLICATION, SIGNING, validate

spec = importlib.util.spec_from_file_location("recovery", ROOT / "tools/release/recover-artifacts.py")
recovery = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recovery)
spec = importlib.util.spec_from_file_location("native", ROOT / "tools/release/publish-native.py")
native = importlib.util.module_from_spec(spec)
spec.loader.exec_module(native)


class ReleaseArtifactsTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.manifest = json.loads((ROOT / "connector.json").read_text(encoding="utf-8"))
        self.rows = []
        for platform, architecture in TARGETS.items():
            name = f"{self.manifest['source']['repo'].split('/')[-1]}-{self.manifest['version']}-{platform}-{architecture}.zip"
            folder = "macos" if platform == "macos" else platform + "-" + architecture
            binary = f"bin/{folder}/{self.manifest['runtime']['command']}" + (".exe" if platform == "windows" else "")
            with zipfile.ZipFile(self.directory / name, "w") as archive:
                archive.writestr("connector.json", json.dumps(self.manifest))
                archive.writestr(binary, b"fixture executable")
                for asset in (ROOT / 'ui').rglob('*'):
                    if asset.is_file():
                        archive.write(asset, asset.relative_to(ROOT))
            digest = hashlib.sha256((self.directory / name).read_bytes()).hexdigest()
            row = {"name": name, "platform": platform, "arch": architecture, "checksum": "sha256:" + digest}
            self.rows.append(row)
            self.write(platform + ".json", row)
            (self.directory / (name + ".sha256")).write_text(digest + "  " + name + "\n")
            self.write("provenance-" + platform + ".json", {
                **row, "schemaVersion": 1, "repository": self.manifest["source"]["repo"],
                "revision": self.manifest["source"]["revision"], "commit": "fixture-sha",
                "publish": True, "runId": "123", "runAttempt": "1",
            })

    def write(self, name, value):
        (self.directory / name).write_text(json.dumps(value), encoding="utf-8")

    def check(self):
        return validate_artifacts(self.directory, self.manifest, "fixture-sha", "123")

    def test_embedded_ui_requires_its_declared_script_and_stylesheet(self):
        from artifact_contract import validate_ui
        with tempfile.TemporaryDirectory() as directory:
            archive_path = Path(directory) / 'missing-ui-asset.zip'
            with zipfile.ZipFile(archive_path, 'w') as package:
                package.writestr(self.manifest['ui']['entry'], '<script src="management.js"></script>')
            with zipfile.ZipFile(archive_path) as package:
                with self.assertRaises(KeyError):
                    validate_ui(package, self.manifest)

    def test_recovery_dependencies_belong_to_tool_checkout_not_application_tag(self):
        tagged_app = self.directory / "tagged-app"
        (tagged_app / ".github").mkdir(parents=True)
        (tagged_app / ".github/release-tools.json").write_text('{"baijimu": {"url": "obsolete-cli"}}')
        original = Path.cwd()
        try:
            os.chdir(tagged_app)
            expected = json.loads((ROOT / ".github/release-tools.json").read_text())
            self.assertEqual(native.load_tool_config(), expected)
        finally:
            os.chdir(original)

    def test_complete_original_build_is_recoverable(self):
        self.assertEqual(self.check(), self.rows)

    def test_unsigned_other_commit_or_other_run_cannot_be_published(self):
        path = self.directory / "provenance-windows.json"
        original = json.loads(path.read_text())
        for key, value in [("publish", False), ("commit", "other"), ("runId", "456"),
                           ("revision", "v9.9.9"), ("repository", "other/repo")]:
            with self.subTest(key=key):
                self.write(path.name, {**original, key: value})
                with self.assertRaises(ValueError):
                    self.check()

    def test_artifact_corruption_and_sidecar_mismatch_stop_before_upload(self):
        path = self.directory / self.rows[0]["name"]
        original = path.read_bytes()
        path.write_bytes(original + b"corrupted")
        with self.assertRaisesRegex(ValueError, "digest"):
            self.check()
        path.write_bytes(original)
        (self.directory / (path.name + ".sha256")).write_text("wrong")
        with self.assertRaisesRegex(ValueError, "sidecar"):
            self.check()

    def test_missing_platform_and_path_traversal_are_rejected(self):
        row = {**self.rows[0], "name": "../other.zip"}
        self.write("macos.json", row)
        with self.assertRaisesRegex(ValueError, "filename"):
            self.check()
        self.write("macos.json", self.rows[0])
        (self.directory / "windows.json").unlink()
        with self.assertRaises(FileNotFoundError):
            self.check()

    def test_recovery_rejects_unrelated_or_running_workflows(self):
        run = {"id": 123, "repository": {"full_name": "owner/repo"},
               "path": ".github/workflows/release.yml", "event": "workflow_dispatch", "status": "completed"}
        recovery.validate_run(run, "owner/repo", "123")
        for key, value in [("id", 456), ("path", ".github/workflows/ci.yml"),
                           ("event", "pull_request"), ("status", "in_progress"),
                           ("repository", {"full_name": "other/repo"})]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                recovery.validate_run({**run, key: value}, "owner/repo", "123")

    def test_preflight_separates_verification_signing_and_recovery(self):
        validate({"PUBLISH": "false"})
        configuration = {name: "present" for name in PUBLICATION + SIGNING}
        validate({**configuration, "PUBLISH": "true"})
        validate({**configuration, "CONFIGURATION_ONLY": "true"})
        with self.assertRaisesRegex(ValueError, "Missing release configuration"):
            validate({"CONFIGURATION_ONLY": "true"})
        with self.assertRaisesRegex(ValueError, "cannot publish"):
            validate({**configuration, "CONFIGURATION_ONLY": "true", "PUBLISH": "true"})
        with self.assertRaisesRegex(ValueError, "APPLE_CERTIFICATE"):
            validate({**{name: "present" for name in PUBLICATION}, "PUBLISH": "true"})
        validate({**{name: "present" for name in PUBLICATION}, "PUBLISH": "true", "RECOVERY_RUN_ID": "123"})
        for value in ("abc", "0", "-1"):
            with self.assertRaises(ValueError):
                validate({**configuration, "PUBLISH": "true", "RECOVERY_RUN_ID": value})
        with self.assertRaises(ValueError):
            validate({"PUBLISH": "false", "RECOVERY_RUN_ID": "123"})

    def test_readback_after_creation_retries_only_confirmed_absence(self):
        draft = {"tag_name": "v1.0.0", "draft": True}
        with patch.object(native.time, "sleep"), patch.object(native, "github_release", side_effect=[None, draft]) as read:
            self.assertEqual(native.read_created_release("owner/repo", "v1.0.0"), draft)
            self.assertEqual(read.call_count, 2)
        with patch.object(native, "github_release", side_effect=RuntimeError("denied")) as read:
            with self.assertRaisesRegex(RuntimeError, "denied"):
                native.read_created_release("owner/repo", "v1.0.0")
            self.assertEqual(read.call_count, 1)

    def test_github_auth_or_network_failure_is_not_release_absence(self):
        for response in ["HTTP/2.0 403 Forbidden\n\n{}", "HTTP/2.0 500 Server Error\n\n{}", ""]:
            with patch.object(native.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, response, "private diagnostic")):
                with self.assertRaisesRegex(RuntimeError, "absence was not confirmed"):
                    native.github_release("owner/repo", "v1.0.0")
        response = subprocess.CompletedProcess([], 1, "HTTP/2.0 404 Not Found\r\n\r\n{}", "")
        with patch.object(native.subprocess, "run", side_effect=[response, subprocess.CompletedProcess([], 0, '[[]]', '')]):
            self.assertIsNone(native.github_release("owner/repo", "v1.0.0"))
        response = subprocess.CompletedProcess([], 0, 'HTTP/2.0 200 OK\n\n{"assets": []}', "")
        with patch.object(native.subprocess, "run", return_value=response):
            self.assertEqual(native.github_release("owner/repo", "v1.0.0"), {"assets": []})

    def test_draft_release_is_found_across_pages_after_tag_endpoint_404(self):
        missing = subprocess.CompletedProcess([], 1, "HTTP/2.0 404 Not Found\n\n{}", "")
        draft = {"id": 123, "tag_name": "v1.0.1", "draft": True, "assets": []}
        pages = [[{"tag_name": "v1.0.0"}], [draft]]
        listing = subprocess.CompletedProcess([], 0, json.dumps(pages), "")
        with patch.object(native.subprocess, "run", side_effect=[missing, listing]) as calls:
            self.assertEqual(native.github_release("owner/repo", "v1.0.1"), draft)
            self.assertIn('--paginate', calls.call_args.args[0])
            self.assertIn('--slurp', calls.call_args.args[0])
        denied = subprocess.CompletedProcess([], 1, '', 'private diagnostic')
        with patch.object(native.subprocess, "run", side_effect=[missing, denied]):
            with self.assertRaisesRegex(RuntimeError, "absence was not confirmed"):
                native.github_release("owner/repo", "v1.0.1")
        duplicated = subprocess.CompletedProcess([], 0, json.dumps([[draft, draft]]), '')
        with patch.object(native.subprocess, "run", side_effect=[missing, duplicated]):
            with self.assertRaisesRegex(RuntimeError, "Ambiguous"):
                native.github_release("owner/repo", "v1.0.1")


if __name__ == "__main__":
    unittest.main()
