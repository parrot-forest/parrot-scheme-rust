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

    def test_nested_function_item_does_not_hide_extend(self):
        callee = ("<std::vec::Vec<char> as Extend<char>>::extend::<"
                  "Map<std::str::Bytes<'_>, fn(u8) -> char {<char as From<u8>>::from}>>")
        self.assertEqual(category(callee), "容器增长候选")

    def test_nested_member_does_not_relabel_outer_method(self):
        callee = "Iterator::map::<u8, fn(u8) -> u8 {<T as CopyValue>::clone}>"
        self.assertEqual(category(callee), "其他调用")

    def test_generic_receiver_and_nested_closure(self):
        for ty in ("&[u8]", "Map<I, {closure@src/f.rs:1:3: 1:4}>",
                   "Option<<X as Trait<T>>::Item>", "fn() -> fn(u8) -> <T as Trait>::Out"):
            with self.subTest(ty=ty):
                self.assertEqual(category("Vec::<u8>::extend::<" + ty + ">"), "容器增长候选")

    def test_function_item_boxing_still_takes_precedence(self):
        self.assertEqual(category("Iterator::map::<Box<T>, fn(T) -> Box<T> {Box::<T>::new}>"),
                         "间接装箱")

    def test_full_mir_line_preserves_qualified_name(self):
        for path, expected in (("vm::Vm::collect", "垃圾回收入口"),
                               ("ResourceBudget::reserve", "资源预算记账"),
                               ("<I as Iterator>::collect::<Vec<(usize, bool)>>", "迭代器收集")):
            signature = called(f"    _1 = {path}(copy _2) -> [return: bb2, unwind continue];")
            self.assertEqual(signature, path)
            self.assertEqual(category(signature), expected)


if __name__ == "__main__":
    unittest.main()
