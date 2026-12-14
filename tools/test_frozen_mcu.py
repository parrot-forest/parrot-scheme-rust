"""固定版本 Cortex-M 仿真器的缓存和来源校验。"""
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from provision_mcu_emulator import FROZEN, SNAPSHOT, VERSION, digest, frozen_archive


class FrozenMcuTest(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.cache = Path(tmp.name)
        self.output = self.cache / 'out'
        self.output.mkdir()
        self.name = 'qemu-system-arm'
        self.local = self.cache / 'qemu-system-arm_8.2.2+ds-0ubuntu1.18_amd64.deb'
        self.local.write_bytes(b'example package')
        self.run = Mock()
        pinned = (*FROZEN[self.name][:3], digest(self.local))
        override = patch.dict(FROZEN, {self.name: pinned})
        override.start()
        self.addCleanup(override.stop)

    def archive(self):
        return frozen_archive(self.name, VERSION, self.cache, self.output, self.run)

    def test_cached_copy_bound_to_hash_and_version(self):
        path, info = self.archive()
        self.run.assert_not_called()
        self.local.write_bytes(b'changed')
        self.assertEqual(path.read_bytes(), b'example package')
        self.assertEqual(info['source'], 'cache')
        self.assertEqual(info['version'], VERSION)

    def test_corrupt_cache_fails_without_fetching(self):
        self.local.write_bytes(b'tampered')
        with self.assertRaisesRegex(ValueError, '摘要'):
            self.archive()
        self.run.assert_not_called()

    def test_reject_extra_package_and_wrong_version(self):
        for name, version in [('unexpected', None), (self.name, '1.0')]:
            with self.assertRaises(ValueError):
                frozen_archive(name, version, self.cache, self.output, self.run)
        self.run.assert_not_called()

    def test_missing_cache_downloads_only_pinned_archive(self):
        self.local.unlink()
        def fetch(command):
            self.assertEqual(command[-1], SNAPSHOT + 'pool/main/q/qemu/' + self.local.name)
            Path(command[-2]).write_bytes(b'example package')
            return CompletedProcess(command, 0)
        self.run.side_effect = fetch
        self.assertEqual(self.archive()[1]['source'], 'snapshot')

    def test_wrong_snapshot_hash_and_interrupted_transfer_fail(self):
        self.local.unlink()
        def partial(command):
            Path(command[-2]).write_bytes(b'incomplete')
            return CompletedProcess(command, 0)
        self.run.side_effect = partial
        with self.assertRaisesRegex(ValueError, '摘要'):
            self.archive()
        self.run.side_effect = None
        self.run.return_value = CompletedProcess([], 28)
        with self.assertRaisesRegex(ValueError, '下载失败'):
            self.archive()


if __name__ == '__main__':
    unittest.main()
