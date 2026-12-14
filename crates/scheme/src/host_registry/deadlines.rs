use super::*;
use std::sync::Condvar;
use std::thread::{self, JoinHandle};
use std::time::Instant;

#[cfg(test)]
mod tests;

const MIN_DELAY: Duration = Duration::from_millis(1);

struct Ticket {
    serial: u64,
    grant: Grant,
    due: Instant,
}
#[derive(Default)]
struct Queue {
    last_serial: u64,
    tickets: Vec<Ticket>,
    stopped: bool,
    worker: Option<JoinHandle<()>>,
}
#[derive(Default)]
struct Timer {
    queue: Mutex<Queue>,
    changed: Condvar,
}
pub(super) struct Deadlines {
    timer: triomphe::Arc<Timer>,
    threaded: bool,
}
impl Deadlines {
    pub(super) fn try_new(threaded: bool) -> Result<Self> {
        if crate::runtime_costs::consume_host_deadline_timer_failure() {
            return Err(Error::allocation_failed(
                "Host deadline timer allocation failed",
            ));
        }
        let timer = triomphe::Arc::try_new(Timer::default())
            .map_err(|_| Error::allocation_failed("Host deadline timer allocation failed"))?;
        Ok(Self { timer, threaded })
    }
    pub(super) fn add(&self, grant: &Grant, remaining: Duration) -> Result<()> {
        let timer = &self.timer;
        let mut q = locked(&timer.queue);
        if q.stopped {
            return Err(Error::try_message(ErrorKind::State, "Registry is closed"));
        }
        let serial = q.last_serial.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "Deadline ticket serial exhausted")
        })?;
        q.tickets
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("Cannot reserve deadline ticket"))?;
        if self.threaded && q.worker.is_none() {
            let timer = timer.clone();
            q.worker = Some(
                thread::Builder::new()
                    .name("scheme-host-deadlines".into())
                    .spawn(move || timer.run())
                    .map_err(|_| {
                        Error::try_message(ErrorKind::Resource, "Cannot start deadline worker")
                    })?,
            );
        }
        q.last_serial = serial;
        q.tickets.push(Ticket {
            serial,
            grant: grant.clone(),
            due: Instant::now() + remaining.max(MIN_DELAY),
        });
        timer.changed.notify_all();
        Ok(())
    }
    pub(super) fn cancel(&self, grant: &Grant) {
        let mut q = locked(&self.timer.queue);
        q.tickets
            .retain(|t| !triomphe::Arc::ptr_eq(&grant.closed, &t.grant.closed));
        self.timer.changed.notify_all();
    }
    pub(super) fn poll(&self) -> Option<Duration> {
        // Keep a fixed upper bound while allowing the host clock to cancel
        // tickets or add new ones outside the queue lock.
        let through = locked(&self.timer.queue).last_serial;
        let mut cursor = 0;
        loop {
            let grant = {
                let queue = locked(&self.timer.queue);
                let next = queue.tickets.partition_point(|t| t.serial <= cursor);
                let Some(ticket) = queue.tickets.get(next).filter(|t| t.serial <= through) else {
                    break;
                };
                cursor = ticket.serial;
                ticket.grant.clone()
            };
            self.timer.check(&grant);
        }
        locked(&self.timer.queue)
            .tickets
            .iter()
            .map(|t| t.due.saturating_duration_since(Instant::now()))
            .min()
    }
    pub(super) fn shutdown(&self) {
        let removed = {
            let mut q = locked(&self.timer.queue);
            q.stopped = true;
            self.timer.changed.notify_all();
            core::mem::take(&mut q.tickets)
        };
        drop(removed);
    }
    pub(super) fn await_termination(&self, timeout: Duration) -> bool {
        let q = locked(&self.timer.queue);
        if q.worker
            .as_ref()
            .is_some_and(|w| w.thread().id() == thread::current().id())
        {
            return false;
        }
        let (q, _) = self
            .timer
            .changed
            .wait_timeout_while(q, timeout, |q| !q.stopped || q.worker.is_some())
            .unwrap_or_else(|p| p.into_inner());
        q.stopped && q.worker.is_none()
    }
}
impl Timer {
    fn check(&self, grant: &Grant) {
        // 宿主提供的时钟可重入。读取时钟后在授权锁内确认绑定仍有效。
        let remaining = if grant.closed.load(Ordering::Acquire) || grant.authority.is_revoked() {
            Duration::ZERO
        } else {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                grant.admission_window()
            })) {
                Ok(Ok(time)) => time,
                Ok(Err(_)) | Err(_) => {
                    grant.authority.terminate(false, Some(&grant.closed));
                    Duration::ZERO
                }
            }
        };
        if remaining.is_zero() {
            grant.authority.terminate(true, Some(&grant.closed));
        }
        let mut q = locked(&self.queue);
        if let Some(index) = q
            .tickets
            .iter()
            .position(|t| triomphe::Arc::ptr_eq(&grant.closed, &t.grant.closed))
        {
            if remaining.is_zero() {
                // The polling cursor relies on increasing serial order.
                q.tickets.remove(index);
            } else {
                q.tickets[index].due = Instant::now() + remaining.max(MIN_DELAY);
            }
        }
        self.changed.notify_all();
    }
    fn run(&self) {
        let mut q = locked(&self.queue);
        while !q.stopped {
            if let Some(ticket) = q.tickets.iter().min_by_key(|t| t.due) {
                let delay = ticket.due.saturating_duration_since(Instant::now());
                if delay.is_zero() {
                    let grant = ticket.grant.clone();
                    drop(q);
                    self.check(&grant);
                    q = locked(&self.queue);
                } else {
                    q = self
                        .changed
                        .wait_timeout(q, delay)
                        .unwrap_or_else(|p| p.into_inner())
                        .0;
                }
            } else {
                q = self.changed.wait(q).unwrap_or_else(|p| p.into_inner());
            }
        }
        q.worker.take();
        self.changed.notify_all();
    }
}
