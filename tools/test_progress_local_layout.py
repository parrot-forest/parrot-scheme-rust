"""本机目录覆盖不能改变任务状态，也不能进入可提交的导出。"""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from progress_tracker import load_live_state, make_server


class LocalLayoutTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.path = Path(temporary.name) / "layout.json"
        self.state = {"total": 1, "states": {"进行中": 1},
                      "notes": {"code_layout": {"entries": [{"path": "${SCHEME_PROJECT}"}]}}}
        self.layout = {"verified_at": "2026-12-13T00:00:00Z", "entries": [
            {"name": "交付主仓", "path": "/private/example/repository", "role": "语言源码",
             "git": "main", "relation": "独立项目"}]}

    def write(self):
        self.path.write_text(json.dumps(self.layout), encoding="utf-8")

    def test_absent_option_uses_public_paths(self):
        with patch("progress_tracker.load_state", return_value=deepcopy(self.state)):
            self.assertEqual(load_live_state(Path(".")), self.state)

    def test_only_online_directory_changes(self):
        self.layout.update(total=999, states={"已验证": 999}, tasks=[])
        self.write()
        with patch("progress_tracker.load_state", side_effect=lambda _: deepcopy(self.state)):
            live = load_live_state(Path("."), self.path)
            public = load_live_state(Path("."))
        self.assertEqual(public, self.state)
        self.assertEqual(live["total"], 1)
        self.assertEqual(live["states"], {"进行中": 1})
        self.assertNotIn("tasks", live)
        self.assertEqual(live["notes"]["code_layout"]["entries"], self.layout["entries"])

    def test_rejects_incomplete_or_invalid_layout(self):
        for change in ({"entries": []}, {"entries": [None]}, {"entries": [{}]},
                       {"entries": [{**self.layout["entries"][0], "path": 123}]},
                       {"verified_at": ""}):
            with self.subTest(change=change):
                self.path.write_text(json.dumps({**self.layout, **change}))
                with patch("progress_tracker.load_state", return_value=deepcopy(self.state)):
                    with self.assertRaises(ValueError):
                        load_live_state(Path("."), self.path)

    def test_missing_file_fails_without_changing_public_state(self):
        with patch("progress_tracker.load_state", side_effect=lambda _: deepcopy(self.state)):
            with self.assertRaises(FileNotFoundError):
                load_live_state(Path("."), self.path)
            self.assertEqual(load_live_state(Path(".")), self.state)

    def test_server_rejects_layout_inside_repository(self):
        self.write()
        with self.assertRaisesRegex(ValueError, "仓库外"):
            make_server(self.path.parent, port=0, local_layout=self.path)


if __name__ == "__main__":
    unittest.main()
