"""GC 联合验收必须绑定具体测试名、输入、命令与完整日志。"""
import hashlib
import unittest

from check_gc_joint import COMMON, HOST, suite


def receipt(names):
    log = ''.join('test ' + n + ' ... ok\n' for n in names)
    log += f'test result: ok. {len(names)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n'
    return dict(success=True, source_digests={'input': 'v1'}, source_unchanged=True, log=log,
                command=['cargo', 'test', '--offline', '--locked', '--no-fail-fast',
                         '-p', 'parrot-scheme-rust', '--no-default-features', '--features', 'test-support'],
                exit_code=0, failed=0, ignored=0, filtered=0, passed=len(names), tests=len(names),
                log_sha256=hashlib.sha256(log.encode()).hexdigest())


class TestGcJoint(unittest.TestCase):
    def test_valid_no_default(self):
        self.assertEqual(suite(receipt(COMMON), {'input': 'v1'}, False)['required'], COMMON)

    def test_missing_or_duplicate(self):
        for names in [COMMON[1:], COMMON + COMMON[:1]]:
            with self.assertRaisesRegex(ValueError, '缺失或重复'):
                suite(receipt(names), {'input': 'v1'}, False)

    def test_foreign_inputs_or_altered_log(self):
        for override in [dict(source_digests={'input': 'v2'}), dict(log='changed'),
                         dict(source_unchanged=False), dict(ignored=1), dict(command=['true'])]:
            with self.assertRaises(ValueError):
                suite({**receipt(COMMON), **override}, {'input': 'v1'}, False)

    def test_filtered_or_ignored_summary(self):
        for field in ['filtered out', 'ignored']:
            data = receipt(COMMON)
            data['log'] = data['log'].replace('0 ' + field, '1 ' + field)
            data['log_sha256'] = hashlib.sha256(data['log'].encode()).hexdigest()
            with self.assertRaises(ValueError):
                suite(data, {'input': 'v1'}, False)

    def test_workspace_must_include_host(self):
        for names in [COMMON, COMMON + HOST]:
            data = receipt(names)
            data['command'] = ['cargo', 'test', '--offline', '--locked', '--no-fail-fast', '--workspace']
            if names == COMMON:
                with self.assertRaisesRegex(ValueError, '缺失或重复'):
                    suite(data, {'input': 'v1'}, True)
            else:
                self.assertEqual(suite(data, {'input': 'v1'}, True)['required'], names)


if __name__ == '__main__':
    unittest.main()
