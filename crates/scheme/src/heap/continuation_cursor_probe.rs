//! 仅供真实分配器故障测试使用；所有状态推进调用生产Heap入口。
use super::*;
use triomphe::Arc;

pub struct ContinuationCursorProbe {
    heap: Heap,
    root: Value,
    symbol: Arc<str>,
}
impl ContinuationCursorProbe {
    /// 故障注入前建立夹具；之后游标是续延的最后所有者。
    pub fn new() -> Result<Self> {
        let mut probe = Self::tracing()?;
        probe.detach_source()?;
        Ok(probe)
    }
    /// 保留堆所有者，用于扫描future自身分配失败的验证。
    pub fn tracing() -> Result<Self> {
        let mut heap = Heap::new(32, 8 << 20);
        let symbol = Arc::<str>::from("continuation-source-probe");
        let source = Arc::new(crate::vm::retirement::fixture(64, 4096, &symbol));
        let root = heap.alloc(Object::Continuation(source.clone()))?;
        heap.begin_empty_collection(0, None)?;
        let mut roots = Worklist::new();
        roots.push(root.clone());
        heap.supply_collection_roots(&mut roots, &mut Worklist::new())?;
        for _ in 0..1000 {
            heap.advance_collection(&[], 1, None)?;
            if Arc::strong_count(&source) == 3 {
                break;
            }
        }
        assert_eq!(
            Arc::strong_count(&source),
            3,
            "fixture must suspend its source trace"
        );
        drop(source);
        Ok(Self { heap, root, symbol })
    }
    pub fn detach_source(&mut self) -> Result<()> {
        self.heap.replace(&self.root, Object::Eof)
    }
    pub fn trace_slice(&mut self) -> Result<bool> {
        self.heap
            .advance_collection(&[], 1, None)
            .map(|p| p == CollectionProgress::Complete)
    }
    pub fn discard(&mut self) {
        self.heap.discard_collection();
    }
    pub fn step(&mut self) -> Result<bool> {
        self.heap.retire_collection_slice(None)?;
        Ok(!self.heap.has_retired_collection())
    }
    pub fn references(&self) -> usize {
        Arc::strong_count(&self.symbol)
    }
    pub fn heap_bytes(&self) -> usize {
        self.heap.bytes
    }
    pub fn recover(&mut self) -> Result<()> {
        for _ in 0..10000 {
            if self.step()? {
                break;
            }
        }
        assert!(!self.heap.has_retired_collection());
        self.heap.begin_empty_collection(0, None)?;
        let mut roots = Worklist::new();
        roots.push(self.root.clone());
        self.heap
            .supply_collection_roots(&mut roots, &mut Worklist::new())?;
        for _ in 0..10000 {
            if self.heap.advance_collection(&[], 1, None)? == CollectionProgress::Complete {
                break;
            }
        }
        self.heap.finish_collection()?;
        self.heap.get(&self.root)?;
        Ok(())
    }
}
