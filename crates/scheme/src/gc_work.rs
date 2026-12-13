use alloc::vec::Vec;

/// Counts stack frames and their payloads against one cancellation interval.
pub(crate) struct RootScan<'a> {
    cancellation: Option<&'a crate::Cancellation>,
    remaining: usize,
}
impl<'a> RootScan<'a> {
    pub fn new(cancellation: Option<&'a crate::Cancellation>) -> Self {
        Self {
            cancellation,
            remaining: 0,
        }
    }
    pub(crate) fn checkpoint(&self) -> crate::Result<()> {
        self.cancellation.map_or(Ok(()), crate::Cancellation::check)
    }
    fn refill(&mut self) -> crate::Result<()> {
        if self.remaining == 0 {
            if let Some(token) = self.cancellation {
                token.check()?;
            }
            self.remaining = 64;
        }
        Ok(())
    }
    pub fn visit(&mut self) -> crate::Result<()> {
        self.refill()?;
        self.remaining -= 1;
        Ok(())
    }
    #[cfg(test)]
    pub fn copy_iter<'b, T: Clone + 'b>(
        &mut self,
        out: &mut Worklist<T>,
        values: impl Iterator<Item = &'b T>,
    ) -> crate::Result<()> {
        out.check()?;
        if self.cancellation.is_none() {
            out.extend(values.cloned());
        } else {
            for value in values {
                self.visit()?;
                out.push(value.clone());
                out.check()?;
            }
        }
        out.check()
    }
    #[cfg(test)]
    pub fn copy<T: Clone>(
        &mut self,
        out: &mut impl TraceSink<T>,
        mut values: &[T],
    ) -> crate::Result<()> {
        if self.cancellation.is_none() {
            out.extend_from_slice(values);
            return Ok(());
        }
        while !values.is_empty() {
            self.refill()?;
            let n = values.len().min(self.remaining);
            let (head, tail) = values.split_at(n);
            out.extend_from_slice(head);
            self.remaining -= n;
            values = tail;
        }
        Ok(())
    }
}

pub(crate) trait TraceSink<T: Clone> {
    fn push(&mut self, value: T);
    fn check(&self) -> crate::Result<()> {
        Ok(())
    }
    fn extend(&mut self, values: impl IntoIterator<Item = T>) {
        for value in values {
            self.push(value);
        }
    }
    fn extend_from_slice(&mut self, values: &[T]) {
        self.extend(values.iter().cloned());
    }
}

impl<T: Clone> TraceSink<T> for Vec<T> {
    fn push(&mut self, value: T) {
        Vec::push(self, value);
    }
}

/// A page over a fixed number of indexed containers. Entire skipped slices
/// are skipped in O(1); the supplied projector runs only for this page's items.
/// The owner must not mutate its input until traversal completes or restarts.
pub(crate) struct RootPage<'a, T: TraceSink<crate::heap::Value>> {
    out: &'a mut T,
    skip: usize,
    remaining: usize,
    visited: usize,
    more: bool,
}
impl<'a, T: TraceSink<crate::heap::Value>> RootPage<'a, T> {
    pub(crate) fn new(out: &'a mut T, offset: usize, limit: usize) -> Self {
        Self {
            out,
            skip: offset,
            remaining: limit.min(64),
            visited: 0,
            more: false,
        }
    }
    pub(crate) fn indexed(
        &mut self,
        len: usize,
        mut value: impl FnMut(usize) -> Option<crate::heap::Value>,
    ) {
        let start = self.skip.min(len);
        self.skip -= start;
        let count = (len - start).min(self.remaining);
        for index in start..start + count {
            if let Some(value) = value(index) {
                self.out.push(value);
            }
        }
        self.remaining -= count;
        self.visited += count;
        self.more |= start + count < len;
    }
    pub(crate) fn slice(&mut self, values: &[crate::heap::Value]) {
        self.indexed(values.len(), |i| Some(values[i].clone()));
    }
    pub(crate) fn finish(self, offset: &mut usize) -> bool {
        *offset += self.visited;
        !self.more
    }
}
impl<T: TraceSink<crate::heap::Value>> TraceSink<crate::heap::Value> for RootPage<'_, T> {
    fn push(&mut self, value: crate::heap::Value) {
        self.indexed(1, |_| Some(value.clone()));
    }
    fn extend_from_slice(&mut self, values: &[crate::heap::Value]) {
        self.slice(values);
    }
}

// A failed trace is incomplete. The collector must discard every mark and
// return before sweeping either heap objects or compiled functions.
pub(crate) struct Worklist<T> {
    values: Vec<T>,
    failed: bool,
}
impl<T> Worklist<T> {
    pub(crate) fn new() -> Self {
        Self {
            values: Vec::new(),
            failed: false,
        }
    }
    fn reserve(&mut self, additional: usize) -> bool {
        if !self.failed && self.values.try_reserve(additional).is_err() {
            self.failed = true;
        }
        !self.failed
    }
    pub(crate) fn failed(&self) -> bool {
        self.failed
    }
    pub(crate) fn check(&self) -> crate::Result<()> {
        if self.failed() {
            return Err(crate::Error::allocation_failed(
                "GC trace workspace allocation failed",
            ));
        }
        Ok(())
    }
    pub(crate) fn pop(&mut self) -> Option<T> {
        self.values.pop()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
    /// Cleanup ignores the failed-trace flag and never dereferences roots.
    pub(crate) fn retire_slice(&mut self, limit: usize) -> bool {
        self.values
            .truncate(self.values.len().saturating_sub(limit));
        self.values.is_empty()
    }
}
impl<T: Clone> TraceSink<T> for Worklist<T> {
    fn check(&self) -> crate::Result<()> {
        Worklist::check(self)
    }
    fn push(&mut self, value: T) {
        if self.reserve(1) {
            self.values.push(value);
        }
    }
    fn extend(&mut self, values: impl IntoIterator<Item = T>) {
        for value in values {
            self.push(value);
            if self.failed {
                break;
            }
        }
    }
    fn extend_from_slice(&mut self, values: &[T]) {
        if self.reserve(values.len()) {
            self.values.extend_from_slice(values);
        }
    }
}
#[cfg(test)]
impl<T> From<Vec<T>> for Worklist<T> {
    fn from(values: Vec<T>) -> Self {
        Self {
            values,
            failed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_pages_skip_prior_containers_without_reading_their_elements() {
        use crate::heap::Value;
        let mut out = Vec::new();
        let mut offset = 10_000;
        let mut page = RootPage::new(&mut out, offset, 5);
        page.indexed(9_000, |_| panic!("projected an already scanned container"));
        let mut reads = Vec::new();
        page.indexed(2_000, |i| {
            reads.push(i);
            Some(Value::Object(i))
        });
        assert!(!page.finish(&mut offset));
        assert_eq!(reads, [1000, 1001, 1002, 1003, 1004]);
        assert_eq!(offset, 10_005);
        assert_eq!(out.len(), 5);
    }

    #[test]
    fn sparse_root_pages_count_empty_positions_and_share_one_limit() {
        use crate::heap::Value;
        let mut out = Vec::new();
        let mut offset = 0;
        let mut reads = 0;
        let mut page = RootPage::new(&mut out, offset, usize::MAX);
        page.indexed(17, |_| {
            reads += 1;
            None
        });
        page.indexed(1000, |i| {
            reads += 1;
            (i == 46).then_some(Value::Object(i))
        });
        page.slice(&[Value::Nil; 0]);
        assert!(!page.finish(&mut offset));
        assert_eq!(reads, 64);
        assert_eq!(offset, 64);
        assert_eq!(out, [Value::Object(46)]);
    }

    #[test]
    fn root_iterators_share_a_cancellation_interval_across_tables() {
        let token = crate::Cancellation::after_polls(2).0;
        let mut scan = RootScan::new(Some(&token));
        let mut work = Worklist::new();
        let values: Vec<_> = (0..256).collect();
        scan.copy_iter(&mut work, values[..17].iter()).unwrap();
        let error = scan.copy_iter(&mut work, values[17..].iter()).unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Cancelled);
        assert_eq!(work.values, values[..64]);
        let mut failed = Worklist::<usize>::new();
        assert!(!failed.reserve(usize::MAX));
        let unused = values
            .iter()
            .inspect(|_| panic!("advanced source of a failed root trace"));
        let error = RootScan::new(None)
            .copy_iter(&mut failed, unused)
            .unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Resource);
    }

    struct CancelAfterFirst {
        token: crate::Cancellation,
        copied: usize,
    }
    impl TraceSink<crate::heap::Value> for CancelAfterFirst {
        fn push(&mut self, _: crate::heap::Value) {
            self.copied += 1;
            if self.copied == 1 {
                self.token.cancel();
            }
        }
    }

    #[test]
    fn cancelled_operand_roots_stop_copying_within_one_block() {
        let token = crate::Cancellation::default();
        let frame = crate::vm::Frame::Preserve(alloc::vec![crate::heap::Value::Nil; 8192]);
        let mut sink = CancelAfterFirst {
            token: token.clone(),
            copied: 0,
        };
        let error = frame
            .roots(&mut sink, &mut RootScan::new(Some(&token)))
            .unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Cancelled);
        assert!(
            (1..=64).contains(&sink.copied),
            "copied {} roots after first-root cancellation",
            sink.copied
        );
    }

    #[test]
    fn capacity_failure_is_sticky_and_preserves_queued_values() {
        let mut work = Worklist::new();
        work.push(42_u64);
        assert!(!work.reserve(usize::MAX));
        work.push(7);
        work.extend([8, 9]);
        work.extend_from_slice(&[10, 11]);
        assert!(work.failed());
        assert_eq!(work.pop(), Some(42));
        assert_eq!(work.pop(), None);
    }

    #[test]
    fn queues_single_and_batched_children_in_trace_order() {
        let mut work = Worklist::new();
        work.push(1);
        work.extend([2, 3]);
        work.extend_from_slice(&[4, 5]);
        for expected in (1..=5).rev() {
            assert_eq!(work.pop(), Some(expected));
        }
        assert_eq!(work.pop(), None);
        assert!(!work.failed());
    }
}
