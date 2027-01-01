//! Public API integration: schedule real file reads without OCR model downloads.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use docuforge::job::{Job, JobId, JobStatus};
use docuforge::scheduler::{BatchTask, SchedulerConfig, TaskOutcome, run_batch};

#[test]
fn batch_reads_inputs_in_parallel_without_modifying_them() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "docuforge-scheduler-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&dir).unwrap();

    let tasks = (0..18_u64)
        .map(|id| {
            let input = dir.join(format!("source-{id}.txt"));
            let output = dir.join(format!("result-{id}.json"));
            fs::write(&input, format!("document {id}")).unwrap();
            BatchTask::new(Job::new(JobId(id), input.clone(), output), 10, input)
        })
        .collect();

    let report = run_batch(
        SchedulerConfig {
            workers: 3,
            memory_budget_bytes: 20,
        },
        tasks,
        fs::read_to_string,
    )
    .unwrap();

    assert_eq!(report.tasks.len(), 18);
    assert!(report.peak_estimated_active_bytes <= 20);
    for (id, task) in report.tasks.into_iter().enumerate() {
        assert_eq!(task.job.id(), JobId(id as u64));
        assert_eq!(task.job.status(), JobStatus::Completed);
        assert!(
            matches!(&task.outcome, TaskOutcome::Success(text) if text == &format!("document {id}"))
        );
        assert_eq!(
            fs::read_to_string(task.job.input()).unwrap(),
            format!("document {id}")
        );
        assert!(!PathBuf::from(task.job.output()).exists());
    }
    fs::remove_dir_all(dir).unwrap();
}
