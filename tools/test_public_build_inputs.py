"""公开制品路径规则及证据投影的边界检查。"""
import copy
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from public_build_inputs import (assert_public_binary, public_projection, read_public_report,
                                 target_rustflags, write_public_report)


class PublicBuildInputsTests(unittest.TestCase):
    def test_nested_paths_and_host_keep_source_digest(self):
        original = {'source_sha256': 'a' * 64, 'ok': True, 'tests': 12,
                    '/tmp/private-builder/project/file': ['/tmp/private-builder/cache', 'private-node']}
        before = copy.deepcopy(original)
        value = public_projection(original, '/tmp/private-builder/project',
                                  build_home='/tmp/private-builder', hostname='private-node')
        self.assertEqual(original, before)
        self.assertEqual(value['${SCHEME_REMOTE_ROOT}/file'], ['${SCHEME_BUILD_HOME}/cache', '${SCHEME_BUILD_HOST}'])
        self.assertEqual(value['source_sha256'], 'a' * 64)
        self.assertIs(value['ok'], True)
        self.assertEqual(value['tests'], 12)

    def test_projection_binds_unchanged_original_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            source, output = Path(tmp)/'raw.json', Path(tmp)/'public.json'
            raw = b'{"success": true, "tests": 3}\n'
            source.write_bytes(raw)
            write_public_report(source, output, tmp)
            projected = json.loads(output.read_bytes())
            self.assertEqual(source.read_bytes(), raw)
            self.assertEqual(projected['source_report_sha256'], hashlib.sha256(raw).hexdigest())
            self.assertEqual(projected['report'], {'success': True, 'tests': 3})
            self.assertEqual(read_public_report(source, output, tmp), projected['report'])

    def test_read_public_report_rejects_modified_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            source, output = Path(tmp)/'raw.json', Path(tmp)/'public.json'
            source.write_text('{"success": true, "tests": 3}')
            write_public_report(source, output, tmp)
            source.write_text('{"success": false, "tests": 3}')
            with self.assertRaises(ValueError):
                read_public_report(source, output, tmp)

    def test_read_public_report_rejects_forged_payload_and_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            source, output = Path(tmp)/'raw.json', Path(tmp)/'public.json'
            source.write_text('{"success": true, "tests": 3}')
            write_public_report(source, output, tmp)
            original = json.loads(output.read_bytes())
            for field, replacement in [('source_report_sha256', '0'*64),
                                       ('report', {'success': True, 'tests': 999}),
                                       ('schema_version', 2)]:
                with self.subTest(field=field):
                    altered = dict(original, **{field: replacement})
                    output.write_text(json.dumps(altered))
                    with self.assertRaises(ValueError):
                        read_public_report(source, output, tmp)

    def test_binary_with_build_root_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/'artifact'
            path.write_bytes(b'\x7fELF\x00' + (tmp+'/private.rs').encode())
            with self.assertRaises(ValueError):
                assert_public_binary(path, tmp)

    def test_binary_with_toolchain_home_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/'artifact'
            path.write_bytes((str(Path.home())+'/cache/dependency.rs').encode())
            with self.assertRaises(ValueError):
                assert_public_binary(path, tmp)

    def test_mapped_binary_is_allowed(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/'artifact'
            path.write_bytes(b'\x7fELF\x00/parrot-scheme-rust/src/lib.rs')
            assert_public_binary(path, tmp)

    def test_flags_preserve_linker_and_use_specific_prefix_last(self):
        flags = target_rustflags('/tmp/project', '-C link-self-contained=yes')
        self.assertTrue(flags.startswith('-C link-self-contained=yes '))
        self.assertTrue(flags.endswith('--remap-path-prefix=/tmp/project=/parrot-scheme-rust'))
        with self.assertRaises(ValueError):
            target_rustflags('/tmp/invalid directory')


if __name__ == '__main__':
    unittest.main()
