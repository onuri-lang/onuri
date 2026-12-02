//! A single-threaded executor with one task slot per connection: a ready queue of slots,
//! wakers that queue their slot, and cancellation by dropping the task.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

type Task = Pin<Box<dyn Future<Output = ()>>>;

/// The slots woken and not yet polled, in the order they were woken.
type ReadyQueue = Arc<Mutex<VecDeque<usize>>>;

/// Wakes one slot: queues it once.
struct SlotWaker {
    slot: usize,
    ready: ReadyQueue,
}

impl Wake for SlotWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut q = self.ready.lock().unwrap();
        if !q.contains(&self.slot) {
            q.push_back(self.slot);
        }
    }
}

pub struct Executor {
    tasks: Vec<Option<Task>>,
    wakers: Vec<Waker>,
    ready: ReadyQueue,
}

impl Executor {
    pub fn new(slots: usize) -> Executor {
        let ready: ReadyQueue = Arc::default();
        let wakers = (0..slots)
            .map(|slot| {
                Waker::from(Arc::new(SlotWaker {
                    slot,
                    ready: ready.clone(),
                }))
            })
            .collect();
        Executor {
            tasks: (0..slots).map(|_| None).collect(),
            wakers,
            ready,
        }
    }

    /// Whether `slot` holds a task that has not ended.
    pub fn live(&self, slot: usize) -> bool {
        self.tasks[slot].is_some()
    }

    /// Starts a task in an empty slot and queues its first poll.
    pub fn spawn(&mut self, slot: usize, task: impl Future<Output = ()> + 'static) {
        assert!(self.tasks[slot].is_none(), "slot {slot} is busy");
        self.tasks[slot] = Some(Box::pin(task));
        self.wakers[slot].wake_by_ref();
    }

    /// Polls ready tasks until none is ready. A task that ends leaves its slot empty, after
    /// dropping what it held.
    pub fn run(&mut self) {
        loop {
            let next = self.ready.lock().unwrap().pop_front();
            let Some(slot) = next else {
                return;
            };
            let Some(task) = self.tasks[slot].as_mut() else {
                continue;
            };
            let mut cx = Context::from_waker(&self.wakers[slot]);
            if let Poll::Ready(()) = task.as_mut().poll(&mut cx) {
                self.tasks[slot] = None;
            }
        }
    }

    /// Destroys the task in `slot` where it stopped, dropping what it holds.
    pub fn cancel(&mut self, slot: usize) {
        self.tasks[slot] = None;
    }
}
