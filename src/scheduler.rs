//! Memory-admitted, bounded-concurrency execution for independent batch tasks.
//!
//! This is the M4 scheduling foundation. The memory budget limits **estimated
//! active task work**, not RSS, payloads already allocated by the caller, queued
//! task metadata, or completed results. Supply lightweight payloads such as paths
//! and decode images inside the worker closure.
//!
//! All input tasks must be pending and have a unique `JobId`. Results are
//! returned in submission order even if workers finish out of order. A task
//! error or panic fails that task without stopping unrelated tasks.

use std::collections::HashSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;

use crate::job::{Job, JobId, JobStatus};

const MAX_WORKERS: usize = 64;

/// Upper bounds on concurrent workers and estimated active-work memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerConfig {
    pub workers: usize,
    pub memory_budget_bytes: u64,
}

impl SchedulerConfig {
    fn validate(self) -> Result<(), SchedulerError> {
        if !(1..=MAX_WORKERS).contains(&self.workers) {
            return Err(SchedulerError::InvalidWorkerCount(self.workers));
        }
        if self.memory_budget_bytes == 0 {
            return Err(SchedulerError::ZeroMemoryBudget);
        }
        Ok(())
    }
}

/// One pending job and its lightweight processing input.
///
/// `estimated_memory_bytes` is an admission estimate, not a hard RAM cap.
#[derive(Debug)]
pub struct BatchTask<T> {
    pub job: Job,
    pub estimated_memory_bytes: u64,
    pub payload: T,
}

impl<T> BatchTask<T> {
    pub fn new(job: Job, estimated_memory_bytes: u64, payload: T) -> Self {
        Self {
            job,
            estimated_memory_bytes,
            payload,
        }
    }
}

/// Outcome of a single task, independent of the rest of the batch.
#[derive(Debug)]
pub enum TaskOutcome<R, E> {
    Success(R),
    Error(E),
    /// The user-supplied processor panicked; the worker recovered.
    Panicked,
}

/// The completed job retains its ID, paths, and terminal lifecycle state.
#[derive(Debug)]
pub struct FinishedTask<R, E> {
    pub job: Job,
    pub outcome: TaskOutcome<R, E>,
}

/// Outcomes in submission order and a measured *estimated-admission* peak.
#[derive(Debug)]
pub struct BatchReport<R, E> {
    pub tasks: Vec<FinishedTask<R, E>>,
    pub peak_estimated_active_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerError {
    InvalidWorkerCount(usize),
    ZeroMemoryBudget,
    ZeroTaskEstimate(JobId),
    TaskExceedsBudget {
        id: JobId,
        estimated_bytes: u64,
        budget_bytes: u64,
    },
    JobNotPending(JobId),
    DuplicateJobId(JobId),
    WorkerPanicked,
    IncompleteResults {
        expected: usize,
        received: usize,
    },
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorkerCount(n) => {
                write!(f, "worker count must be 1..={MAX_WORKERS}, got {n}")
            }
            Self::ZeroMemoryBudget => write!(f, "memory budget must be greater than zero"),
            Self::ZeroTaskEstimate(id) => write!(f, "job {} has a zero memory estimate", id.0),
            Self::TaskExceedsBudget {
                id,
                estimated_bytes,
                budget_bytes,
            } => write!(
                f,
                "job {} needs an estimated {estimated_bytes} bytes, exceeding the {budget_bytes}-byte budget",
                id.0
            ),
            Self::JobNotPending(id) => write!(f, "job {} is not pending", id.0),
            Self::DuplicateJobId(id) => write!(f, "duplicate job ID {}", id.0),
            Self::WorkerPanicked => write!(f, "an internal scheduler worker panicked"),
            Self::IncompleteResults { expected, received } => write!(
                f,
                "scheduler returned {received} of {expected} task results"
            ),
        }
    }
}

impl std::error::Error for SchedulerError {}

struct BudgetState {
    admitted_bytes: u64,
    peak_bytes: u64,
}

struct MemoryBudget {
    limit: u64,
    state: Mutex<BudgetState>,
    released: Condvar,
}

/// RAII permit: even a failed or panicking task releases its estimated bytes.
struct MemoryPermit<'a> {
    budget: &'a MemoryBudget,
    bytes: u64,
}

impl MemoryBudget {
    fn new(limit: u64) -> Self {
        Self {
            limit,
            state: Mutex::new(BudgetState {
                admitted_bytes: 0,
                peak_bytes: 0,
            }),
            released: Condvar::new(),
        }
    }

    // Caller validation guarantees 0 < bytes <= self.limit.
    fn acquire(&self, bytes: u64) -> MemoryPermit<'_> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while state.admitted_bytes > self.limit - bytes {
            state = self.released.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.admitted_bytes += bytes;
        state.peak_bytes = state.peak_bytes.max(state.admitted_bytes);
        MemoryPermit {
            budget: self,
            bytes,
        }
    }

    fn peak(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .peak_bytes
    }
}

impl Drop for MemoryPermit<'_> {
    fn drop(&mut self) {
        let mut state = self.budget.state.lock().unwrap_or_else(|e| e.into_inner());
        state.admitted_bytes -= self.bytes;
        drop(state);
        self.budget.released.notify_all();
    }
}

/// Execute independent jobs with bounded task/result queues and memory admission.
///
/// The processor runs on worker threads and must be safe to call concurrently.
/// Each input is consumed exactly once. Results are returned in submission order.
/// Validation rejects the entire batch before starting work if any task is
/// invalid. User processor errors and panics are recorded per job.
///
/// The provided task vector and returned results are *not* memory-budgeted;
/// use lightweight task payloads (e.g. file paths). This is an admission-control
/// component, **not** a hard RSS limit or a yet-integrated OCR batch command.
///
/// The processor must own any thread-local state needed for safe concurrent
/// execution. The OCR model's sharing strategy will be decided separately.
pub fn run_batch<T, R, E, F>(
    config: SchedulerConfig,
    tasks: Vec<BatchTask<T>>,
    process: F,
) -> Result<BatchReport<R, E>, SchedulerError>
where
    T: Send + 'static,
    R: Send + 'static,
    E: Send + 'static,
    F: Fn(T) -> Result<R, E> + Send + Sync + 'static,
{
    config.validate()?;

    let mut seen = HashSet::with_capacity(tasks.len());
    for task in &tasks {
        let id = task.job.id();
        if task.job.status() != JobStatus::Pending {
            return Err(SchedulerError::JobNotPending(id));
        }
        if !seen.insert(id) {
            return Err(SchedulerError::DuplicateJobId(id));
        }
        if task.estimated_memory_bytes == 0 {
            return Err(SchedulerError::ZeroTaskEstimate(id));
        }
        if task.estimated_memory_bytes > config.memory_budget_bytes {
            return Err(SchedulerError::TaskExceedsBudget {
                id,
                estimated_bytes: task.estimated_memory_bytes,
                budget_bytes: config.memory_budget_bytes,
            });
        }
    }

    let expected = tasks.len();
    if expected == 0 {
        return Ok(BatchReport {
            tasks: Vec::new(),
            peak_estimated_active_bytes: 0,
        });
    }

    // A separate producer is essential: producing all tasks on the collector
    // thread could deadlock when both bounded channels become full.
    let queue_capacity = config.workers * 2;
    let (task_tx, task_rx) = mpsc::sync_channel::<(usize, BatchTask<T>)>(queue_capacity);
    let (result_tx, result_rx) = mpsc::sync_channel::<(usize, FinishedTask<R, E>)>(queue_capacity);
    let shared_rx = Arc::new(Mutex::new(task_rx));
    let memory = Arc::new(MemoryBudget::new(config.memory_budget_bytes));
    let processor = Arc::new(process);

    let mut workers = Vec::with_capacity(config.workers);
    for _ in 0..config.workers {
        let rx = Arc::clone(&shared_rx);
        let tx = result_tx.clone();
        let memory = Arc::clone(&memory);
        let process = Arc::clone(&processor);

        workers.push(thread::spawn(move || {
            loop {
                // Hold the receiver lock only while receiving, never during
                // admission or work: multiple tasks can execute concurrently.
                let received = {
                    let receiver = rx.lock().unwrap_or_else(|e| e.into_inner());
                    receiver.recv()
                };
                let (index, mut task) = match received {
                    Ok(item) => item,
                    Err(_) => break,
                };

                let permit = memory.acquire(task.estimated_memory_bytes);
                task.job
                    .transition(JobStatus::Running)
                    .expect("validated jobs must start pending");

                let processing = catch_unwind(AssertUnwindSafe(|| process(task.payload)));
                // Release estimated work memory even on processor error/panic.
                drop(permit);

                let outcome = match processing {
                    Ok(Ok(value)) => {
                        task.job
                            .transition(JobStatus::Completed)
                            .expect("running job");
                        TaskOutcome::Success(value)
                    }
                    Ok(Err(error)) => {
                        task.job.transition(JobStatus::Failed).expect("running job");
                        TaskOutcome::Error(error)
                    }
                    Err(_) => {
                        task.job.transition(JobStatus::Failed).expect("running job");
                        TaskOutcome::Panicked
                    }
                };
                if tx
                    .send((
                        index,
                        FinishedTask {
                            job: task.job,
                            outcome,
                        },
                    ))
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    drop(result_tx);

    let producer = thread::spawn(move || {
        for (index, task) in tasks.into_iter().enumerate() {
            if task_tx.send((index, task)).is_err() {
                return false;
            }
        }
        true
    });

    // Drain results while the producer and workers are active: avoids a
    // producer -> worker -> result-channel cyclic wait.
    let mut collected = Vec::with_capacity(expected);
    while let Ok(finished) = result_rx.recv() {
        collected.push(finished);
    }

    let produced_all = producer.join().unwrap_or(false);
    let mut worker_panicked = false;
    for handle in workers {
        if handle.join().is_err() {
            worker_panicked = true;
        }
    }
    if worker_panicked {
        return Err(SchedulerError::WorkerPanicked);
    }
    if !produced_all || collected.len() != expected {
        return Err(SchedulerError::IncompleteResults {
            expected,
            received: collected.len(),
        });
    }
    collected.sort_unstable_by_key(|(index, _)| *index);
    Ok(BatchReport {
        tasks: collected.into_iter().map(|(_, task)| task).collect(),
        peak_estimated_active_bytes: memory.peak(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn job(id: u64) -> Job {
        Job::new(
            JobId(id),
            PathBuf::from(format!("input-{id}.png")),
            PathBuf::from(format!("output-{id}.json")),
        )
    }

    fn config(workers: usize, budget: u64) -> SchedulerConfig {
        SchedulerConfig {
            workers,
            memory_budget_bytes: budget,
        }
    }

    #[test]
    fn empty_batch_is_valid() {
        let report =
            run_batch::<(), (), (), _>(config(2, 100), vec![], |_| Ok(())).expect("empty batch");
        assert!(report.tasks.is_empty());
        assert_eq!(report.peak_estimated_active_bytes, 0);
    }

    #[test]
    fn output_order_is_submission_order() {
        let tasks = (0..16)
            .map(|n| BatchTask::new(job(n), 1, n))
            .collect::<Vec<_>>();
        let report = run_batch(config(4, 4), tasks, |n| {
            if n == 0 {
                thread::sleep(Duration::from_millis(25));
            }
            Ok::<_, ()>(n * 10)
        })
        .unwrap();
        assert_eq!(report.tasks.len(), 16);
        for (index, finished) in report.tasks.iter().enumerate() {
            assert_eq!(finished.job.id(), JobId(index as u64));
            assert_eq!(finished.job.status(), JobStatus::Completed);
            assert!(
                matches!(&finished.outcome, TaskOutcome::Success(value) if *value == (index as u64) * 10)
            );
        }
        assert!(report.peak_estimated_active_bytes <= 4);
    }

    #[test]
    fn byte_budget_prevents_over_admission() {
        let concurrent = Arc::new(AtomicUsize::new(0));
        let max_concurrent = Arc::new(AtomicUsize::new(0));
        let in_flight = Arc::clone(&concurrent);
        let maximum = Arc::clone(&max_concurrent);
        let tasks = (0..8)
            .map(|n| BatchTask::new(job(n), 60, n))
            .collect::<Vec<_>>();
        let report = run_batch(config(4, 100), tasks, move |n| {
            let active = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            maximum.fetch_max(active, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(4));
            in_flight.fetch_sub(1, Ordering::SeqCst);
            Ok::<_, ()>(n)
        })
        .unwrap();
        assert_eq!(max_concurrent.load(Ordering::SeqCst), 1);
        assert_eq!(concurrent.load(Ordering::SeqCst), 0);
        assert_eq!(report.peak_estimated_active_bytes, 60);
    }

    #[test]
    fn failures_and_panics_do_not_abort_other_jobs() {
        let tasks = (0..4)
            .map(|n| BatchTask::new(job(n), 1, n))
            .collect::<Vec<_>>();
        let report = run_batch(config(2, 2), tasks, |n| -> Result<u64, &'static str> {
            match n {
                1 => Err("unreadable image"),
                2 => panic!("simulated processor panic"),
                _ => Ok(n),
            }
        })
        .unwrap();
        assert!(matches!(&report.tasks[0].outcome, TaskOutcome::Success(0)));
        assert!(matches!(
            &report.tasks[1].outcome,
            TaskOutcome::Error("unreadable image")
        ));
        assert!(matches!(&report.tasks[2].outcome, TaskOutcome::Panicked));
        assert!(matches!(&report.tasks[3].outcome, TaskOutcome::Success(3)));
        assert_eq!(report.tasks[0].job.status(), JobStatus::Completed);
        assert_eq!(report.tasks[1].job.status(), JobStatus::Failed);
        assert_eq!(report.tasks[2].job.status(), JobStatus::Failed);
        assert_eq!(report.tasks[3].job.status(), JobStatus::Completed);
    }

    #[test]
    fn invalid_worker_count_or_budget_is_rejected() {
        let tasks = vec![BatchTask::new(job(1), 1, ())];
        assert!(matches!(
            run_batch(config(0, 1), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::InvalidWorkerCount(0))
        ));
        let tasks = vec![BatchTask::new(job(1), 1, ())];
        assert!(matches!(
            run_batch(config(65, 1), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::InvalidWorkerCount(65))
        ));
        let tasks = vec![BatchTask::new(job(1), 1, ())];
        assert!(matches!(
            run_batch(config(1, 0), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::ZeroMemoryBudget)
        ));
    }

    #[test]
    fn zero_and_oversized_estimates_are_rejected() {
        let tasks = vec![BatchTask::new(job(1), 0, ())];
        assert!(matches!(
            run_batch(config(1, 100), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::ZeroTaskEstimate(JobId(1)))
        ));
        let tasks = vec![BatchTask::new(job(1), 101, ())];
        assert!(matches!(
            run_batch(config(1, 100), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::TaskExceedsBudget {
                id: JobId(1),
                estimated_bytes: 101,
                budget_bytes: 100
            })
        ));
    }

    #[test]
    fn duplicate_ids_and_non_pending_jobs_are_rejected() {
        let tasks = vec![BatchTask::new(job(1), 1, ()), BatchTask::new(job(1), 1, ())];
        assert!(matches!(
            run_batch(config(2, 100), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::DuplicateJobId(JobId(1)))
        ));
        let mut running = job(4);
        running.transition(JobStatus::Running).unwrap();
        let tasks = vec![BatchTask::new(running, 1, ())];
        assert!(matches!(
            run_batch(config(1, 100), tasks, |_| Ok::<_, ()>(())),
            Err(SchedulerError::JobNotPending(JobId(4)))
        ));
    }
}
