"""迁移验收只接受同源、完整且日志摘要一致的工作区收据。"""
import copy
import unittest
from current_java_migration import sha, workspace_results


class WorkspaceReceiptTests(unittest.TestCase):
    def receipt(self, support=False):
        log = 'test example ... ok\n'
        return dict(command=['cargo', 'test', '--offline', '--locked', '--no-fail-fast', '--workspace']
                    + (['--features', 'parrot-scheme-rust/test-support'] if support else []),
                    exit_code=0, success=True, source_unchanged=True, source_digests={'a': 'digest'},
                    failed=0, ignored=0, filtered=0, passed=1, tests=1, log=log, log_sha256=sha(log.encode()))

    def test_default_and_fault_support_are_complete(self):
        for support in (False, True):
            self.assertEqual(workspace_results(self.receipt(support), {'a': 'digest'}), {'example': 1})

    def test_filters_and_no_std_are_not_full_std(self):
        for flags in (['--', '--skip', 'example'], ['--no-default-features'], ['--lib'], ['--features', 'unknown']):
            receipt = self.receipt()
            receipt['command'].extend(flags)
            with self.assertRaises(ValueError):
                workspace_results(receipt, {'a': 'digest'})

    def test_changed_sources_and_failed_or_incomplete_runs_are_rejected(self):
        for field, value in [('source_unchanged', False), ('source_digests', {'a': 'changed'}),
                             ('exit_code', 1), ('failed', 1), ('filtered', 1), ('ignored', 1),
                             ('success', False), ('passed', 2), ('tests', 2)]:
            receipt = copy.deepcopy(self.receipt(True))
            receipt[field] = value
            with self.assertRaises(ValueError):
                workspace_results(receipt, {'a': 'digest'})

    def test_log_tampering_is_rejected(self):
        receipt = self.receipt()
        receipt['log'] += 'test fabricated ... ok\n'
        with self.assertRaises(ValueError):
            workspace_results(receipt, {'a': 'digest'})


if __name__ == '__main__':
    unittest.main()
