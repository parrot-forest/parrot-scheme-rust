import unittest
from check_allocation_boundaries import PREFIX, boundary, category, verify_review


class BoundaryTest(unittest.TestCase):
    def call(self, name, path="files.rs", src="", kind=None):
        path = PREFIX + path
        row = dict(file=path, line=1, callee=name, category=kind or category(name))
        return boundary(row, {path: src})

    def test_reserve_is_scoped_to_file(self):
        self.assertIsNotNone(self.call("FileSlot::reserve"))
        with self.assertRaises(ValueError):
            self.call("FileSlot::reserve", "other.rs")

    def test_unknown_reserve(self):
        with self.assertRaises(ValueError):
            self.call("Vec::<u8>::reserve")

    def test_error_marker_changes(self):
        args = ("std::boxed::Box::<OutputCancelled>::new", "compilation_inspector.rs")
        self.assertIsNotNone(self.call(*args, "struct OutputCancelled;"))
        with self.assertRaises(ValueError):
            self.call(*args, "struct OutputCancelled(String);")

    def test_new_box(self):
        with self.assertRaises(ValueError):
            self.call("alloc::boxed::Box::<String>::new")

    def test_new_collection(self):
        for name in ("Iterator::collect::<Vec<u8>>", "Vec::<u8>::from_iter",
                     "Iterator::unzip", "<Cancellation as Default>::default"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                self.call(name)

    def test_category_tampering(self):
        with self.assertRaises(ValueError):
            self.call("Iterator::collect::<Vec<u8>>", kind="其他调用")

    def test_gc_collect(self):
        self.assertIsNone(self.call("vm::Vm::collect", "vm.rs"))

    def test_changed_source(self):
        with self.assertRaises(ValueError):
            verify_review({"files": {"file": "old"}, "decisions": []}, {"file": "new"}, [])

    def test_call_multiplicity(self):
        row = dict(line=9, file="file", profile="std")
        review = dict(files={}, decisions=[row])
        verify_review(review, {}, [row])
        for rows in ([], [row, row], [dict(row, line=10)]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                verify_review(review, {}, rows)


if __name__ == "__main__":
    unittest.main()
