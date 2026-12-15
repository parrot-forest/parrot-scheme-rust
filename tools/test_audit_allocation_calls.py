"""分配索引必须区分同名函数，同时保留间接调用。"""
import unittest

from audit_allocation_calls import called, category


class AllocationCategoryTest(unittest.TestCase):
    def test_vm_collect_only(self):
        self.assertEqual(category("vm::Vm::collect"), "垃圾回收入口")
        for callee in ("other::Vm::collect", "<T as Iterator>::collect::<Vec<u8>>"):
            self.assertEqual(category(callee), "迭代器收集")

    def test_resource_ledger_only(self):
        for callee in ("runtime_costs::reserve", "ResourceBudget::reserve"):
            self.assertEqual(category(callee), "资源预算记账")
        for callee in ("std::vec::Vec::<bool>::reserve", "alloc::vec::Vec::<u8>::reserve",
                       "values::Roots::reserve", "gc_work::Worklist::<T>::reserve",
                       "other::ResourceBudget::reserve", "copy_work::reserve::<vm::Vm>"):
            self.assertEqual(category(callee), "容量申请或改变表示", callee)

    def test_fallible_reservations_remain_visible(self):
        for method in ("try_reserve_exact", "try_reserve"):
            self.assertEqual(category("alloc::vec::Vec::<u8>::" + method), "可失败预留或构造")

    def test_full_mir_line_preserves_qualified_name(self):
        for path, expected in (("vm::Vm::collect", "垃圾回收入口"),
                               ("ResourceBudget::reserve", "资源预算记账"),
                               ("<I as Iterator>::collect::<Vec<(usize, bool)>>", "迭代器收集")):
            signature = called(f"    _1 = {path}(copy _2) -> [return: bb2, unwind continue];")
            self.assertEqual(signature, path)
            self.assertEqual(category(signature), expected)


if __name__ == "__main__":
    unittest.main()
