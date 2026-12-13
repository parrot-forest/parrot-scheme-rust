"""检查验收保存点、来源和归档内容都能约束最终清单。"""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from build_candidate_checksums import PACKAGES, digest, publish


class CandidateChecksumsTest(unittest.TestCase):
    batch = "sample-r01"
    checkpoint = "20261202T000000Z-01234567"

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.dist = self.root/"dist"
        self.dist.mkdir()
        self.saved = self.root/"docs/progress/checkpoints"/self.checkpoint/"manifest.json"
        self.saved.parent.mkdir(parents=True)
        self.scope_name = "docs/progress/scope.json"
        self.scope = self.saved.parent / self.scope_name
        self.scope.parent.mkdir(parents=True)
        self.reference = dict(revision="1"*40, archive_sha256="2"*64)
        self.scope.write_text(json.dumps(dict(current_jvm_archive_sha256=self.reference["archive_sha256"])))
        self.rows = []
        for kind, suffix in PACKAGES.items():
            archive = self.dist/f"parrot-scheme-{self.batch}-{suffix}.tar.gz"
            archive.write_bytes(kind.encode())
            directory = self.root/"docs/progress/evidence"/f"{self.batch}-{kind}"
            directory.mkdir(parents=True)
            data = dict(success=True, source_unchanged=True, source_digests={"core.rs":"same"},
                        archive=str(archive.relative_to(self.root)), archive_sha256=digest(archive))
            self.record(directory, data)
        self.save_checkpoint()

    def save_checkpoint(self):
        self.saved.write_text(json.dumps(dict(evidence=self.rows, files={self.scope_name: digest(self.scope)})))

    def record(self, directory, data):
        if directory.name.endswith(("-sdk", "-sdk-r02")):
            data.setdefault("shared_examples", self.reference)
        elif directory.name.endswith("-rk3576"):
            data.setdefault("manifest", {"corpus_reference": self.reference})
        else:
            data.setdefault("corpus_reference", self.reference)
        raw = directory/"raw.json"
        raw.write_text(json.dumps(data))
        receipt = directory/"report.json"
        receipt.write_text(json.dumps(dict(passed=True,source_sha256=digest(raw))))
        self.rows.append(dict(id=directory.name, passed=True, report=str(receipt.relative_to(self.root)),
                              report_sha256=digest(receipt)))

    def test_all_four_files_can_be_verified_and_repeated(self):
        path = publish(self.root, self.batch, self.checkpoint)
        run = subprocess.run(["sha256sum", "-c", path.name], cwd=self.dist, capture_output=True, text=True, check=True)
        self.assertEqual(run.stdout.count(": OK"), 4)
        before = path.stat()
        after = publish(self.root, self.batch, self.checkpoint).stat()
        self.assertEqual((before.st_ino, before.st_mtime_ns), (after.st_ino, after.st_mtime_ns))

    def test_tampered_archive_fails_before_writing(self):
        next(self.dist.iterdir()).write_bytes(b"damaged")
        with self.assertRaisesRegex(ValueError,"归档摘要"):
            publish(self.root,self.batch,self.checkpoint)
        self.assertFalse(list(self.dist.glob("*SHA256SUMS")))

    def test_sdk_retry_must_be_explicit_and_bound_to_checkpoint(self):
        identity = f"{self.batch}-sdk-r02"
        directory = self.root/"docs/progress/evidence"/identity
        directory.mkdir()
        archive = self.dist/f"parrot-scheme-{identity}.tar.gz"
        archive.write_bytes(b"retry archive")
        self.record(directory, dict(success=True, source_unchanged=True, source_digests={"core.rs":"same"},
                    archive=str(archive.relative_to(self.root)), archive_sha256=digest(archive)))
        with self.assertRaisesRegex(ValueError,"保存点"):
            publish(self.root,self.batch,self.checkpoint,sdk_attempt=2)
        first, = [r for r in self.rows if r["id"] == f"{self.batch}-sdk"]
        first["passed"] = False
        self.save_checkpoint()
        with self.assertRaises(ValueError):
            publish(self.root,self.batch,self.checkpoint)
        path = publish(self.root,self.batch,self.checkpoint,sdk_attempt=2)
        self.assertIn(archive.name, path.read_text())
        result = subprocess.run(["sha256sum","-c",path.name],cwd=self.dist,check=True,capture_output=True,text=True)
        self.assertEqual(result.stdout.count(": OK"),4)

    def test_two_separately_valid_candidates_cannot_be_mixed(self):
        old = self.rows.pop()
        directory = (self.root/old["report"]).parent
        data = json.loads((directory/"raw.json").read_bytes())
        data["source_digests"]["core.rs"] = "different"
        self.record(directory,data)
        self.save_checkpoint()
        with self.assertRaisesRegex(ValueError,"来源"):
            publish(self.root,self.batch,self.checkpoint)

    def test_changed_receipt_is_rejected(self):
        (self.root/self.rows[0]["report"]).write_text("{}")
        with self.assertRaisesRegex(ValueError,"收据与保存点"):
            publish(self.root,self.batch,self.checkpoint)

    def test_sdk_from_another_batch_requires_matching_jvm_and_real_filename(self):
        old_rows, self.rows = self.rows, []
        ref = dict(revision="1"*40, archive_sha256="2"*64)
        for old in old_rows:
            directory = (self.root / old["report"]).parent
            report = json.loads((directory/"raw.json").read_bytes())
            if directory.name.endswith("-sdk"):
                directory = directory.with_name("earlier-sdk")
                directory.mkdir()
                archive = self.root / report["archive"]
                name = archive.with_name("parrot-scheme-earlier-sdk.tar.gz")
                archive.rename(name)
                report.update(archive=str(name.relative_to(self.root)), shared_examples=ref)
            elif directory.name.endswith("-rk3576"):
                report["manifest"] = {"corpus_reference": ref}
            else:
                report["corpus_reference"] = ref
            self.record(directory,report)
        self.save_checkpoint()
        path = publish(self.root,self.batch,self.checkpoint,sdk_batch="earlier")
        self.assertIn("parrot-scheme-earlier-sdk.tar.gz",path.read_text())
        subprocess.run(["sha256sum","-c",path.name],cwd=self.dist,check=True,capture_output=True)
        row = self.rows.pop()
        directory = (self.root/row["report"]).parent
        report = json.loads((directory/"raw.json").read_bytes())
        report["manifest"]["corpus_reference"]["archive_sha256"]="3"*64
        self.record(directory,report)
        self.save_checkpoint()
        with self.assertRaisesRegex(ValueError,"JVM 来源"):
            publish(self.root,self.batch,self.checkpoint,sdk_batch="earlier")

    def test_same_batch_must_match_checkpoint_jvm(self):
        row = self.rows.pop()
        directory = (self.root/row["report"]).parent
        data = json.loads((directory/"raw.json").read_bytes())
        data["manifest"]["corpus_reference"]["archive_sha256"] = "3"*64
        self.record(directory, data)
        self.save_checkpoint()
        with self.assertRaisesRegex(ValueError, "JVM 来源"):
            publish(self.root, self.batch, self.checkpoint)
        self.assertFalse(list(self.dist.glob("*SHA256SUMS")))

    def test_all_archives_from_the_same_old_snapshot_are_rejected(self):
        self.scope.write_text(json.dumps(dict(current_jvm_archive_sha256="4"*64)))
        self.save_checkpoint()
        with self.assertRaisesRegex(ValueError, "JVM 来源"):
            publish(self.root, self.batch, self.checkpoint)

    def test_edited_checkpoint_scope_is_rejected(self):
        self.scope.write_text("{}")
        with self.assertRaisesRegex(ValueError, "范围摘要"):
            publish(self.root, self.batch, self.checkpoint)

    def test_mixed_report_batches_use_original_archives_and_same_sources(self):
        origins = {kind: 'origin-' + str(i) for i, kind in enumerate(PACKAGES)}
        old_rows, self.rows = self.rows, []
        for old, (kind, suffix) in zip(old_rows, PACKAGES.items()):
            previous = (self.root/old['report']).parent
            data = json.loads((previous/'raw.json').read_bytes())
            directory = previous.with_name(origins[kind]+'-'+kind)
            directory.mkdir()
            archive = self.root/data['archive']
            original_stat = archive.stat()
            renamed = archive.with_name('parrot-scheme-'+origins[kind]+'-'+suffix+'.tar.gz')
            archive.rename(renamed)
            self.assertEqual(renamed.stat().st_ino, original_stat.st_ino)
            data['archive'] = str(renamed.relative_to(self.root))
            self.record(directory, data)
        options = dict(cli_batch=origins['cli-archive'], sdk_batch=origins['sdk'],
                       mcu_batch=origins['cortex-m7-qemu'], rk3576_batch=origins['rk3576'])
        with self.assertRaisesRegex(ValueError, '保存点'):
            publish(self.root, self.batch, self.checkpoint, **options)
        self.save_checkpoint()
        result = publish(self.root, self.batch, self.checkpoint, **options)
        run = subprocess.run(['sha256sum', '-c', result.name], cwd=self.dist,
                             capture_output=True, text=True, check=True)
        self.assertEqual(run.stdout.count(': OK'), 4)
        old = self.rows.pop()
        directory = (self.root/old['report']).parent
        data = json.loads((directory/'raw.json').read_bytes())
        data['source_digests']['core.rs'] = 'different'
        self.record(directory, data)
        self.save_checkpoint()
        with self.assertRaisesRegex(ValueError, '来源'):
            publish(self.root, self.batch, self.checkpoint, **options)

    def test_every_package_override_requires_a_safe_batch(self):
        for name in ('sdk_batch', 'cli_batch', 'mcu_batch', 'rk3576_batch'):
            for value in ('../elsewhere', '', 'UPPER'):
                with self.subTest(name=name, value=value), self.assertRaisesRegex(ValueError, '候选名称'):
                    publish(self.root, self.batch, self.checkpoint, **{name: value})
        self.assertFalse(list(self.dist.glob('*SHA256SUMS')))

    def test_conflicting_checksum_file_is_preserved(self):
        original = b"existing manifest\n"
        path = self.dist/f"parrot-scheme-{self.batch}-SHA256SUMS"
        path.write_bytes(original)
        with self.assertRaisesRegex(ValueError,"已有清单"):
            publish(self.root,self.batch,self.checkpoint)
        self.assertEqual(path.read_bytes(),original)


if __name__ == "__main__":
    unittest.main()
