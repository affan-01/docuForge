use std::path::{Path, PathBuf};

/// A unique identifier assigned to a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobId(pub u64);

/// The current state of a document-processing job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobError {
    InvalidTransition { from: JobStatus, to: JobStatus },
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JobError::InvalidTransition { from, to } => {
                write!(f, "invalid job transition: {from:?} -> {to:?}")
            }
        }
    }
}

impl std::error::Error for JobError {}

/// Represents one document-processing job.

#[derive(Debug)]
pub struct Job {
    id: JobId,
    input: PathBuf,
    output: PathBuf,
    status: JobStatus,
}

impl Job {
    /// Creates a job in the Pending state.
    pub fn new(id: JobId, input: PathBuf, output: PathBuf) -> Self {
        Self {
            id,
            input,
            output,
            status: JobStatus::Pending,
        }
    }

    /// Returns the current state of this job.
    pub fn status(&self) -> JobStatus {
        self.status
    }

    /// Transitions a job to a new state if the transition is valid.
    pub fn transition(&mut self, next: JobStatus) -> Result<(), JobError> {
        let allowed = matches!(
            (self.status, next),
            (JobStatus::Pending, JobStatus::Running)
                | (JobStatus::Pending, JobStatus::Cancelled)
                | (JobStatus::Running, JobStatus::Completed)
                | (JobStatus::Running, JobStatus::Failed)
                | (JobStatus::Running, JobStatus::Cancelled)
        );

        if !allowed {
            return Err(JobError::InvalidTransition {
                from: self.status,
                to: next,
            });
        }

        self.status = next;
        Ok(())
    }

    /// Returns the identifier assigned to this job.
    pub fn id(&self) -> JobId {
        self.id
    }

    /// Returns the input document path.
    pub fn input(&self) -> &Path {
        &self.input
    }

    /// Returns the output document path.
    pub fn output(&self) -> &Path {
        &self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_job_starts_pending() {
        let job = Job::new(
            JobId(1),
            PathBuf::from("input.pdf"),
            PathBuf::from("output.pdf"),
        );

        assert_eq!(job.id(), JobId(1));
        assert_eq!(job.input(), Path::new("input.pdf"));
        assert_eq!(job.output(), Path::new("output.pdf"));
        assert_eq!(job.status(), JobStatus::Pending);
    }

    #[test]
    fn job_can_start_and_complete() {
        let mut job = Job::new(
            JobId(2),
            PathBuf::from("input.pdf"),
            PathBuf::from("output.pdf"),
        );

        assert!(job.transition(JobStatus::Running).is_ok());
        assert_eq!(job.status(), JobStatus::Running);

        assert!(job.transition(JobStatus::Completed).is_ok());
        assert_eq!(job.status(), JobStatus::Completed);
    }

    #[test]
    fn pending_job_can_be_cancelled() {
        let mut job = Job::new(
            JobId(3),
            PathBuf::from("input.pdf"),
            PathBuf::from("output.pdf"),
        );

        assert!(job.transition(JobStatus::Cancelled).is_ok());
        assert_eq!(job.status(), JobStatus::Cancelled);
    }

    #[test]
    fn invalid_transition_preserves_original_state() {
        let mut job = Job::new(
            JobId(4),
            PathBuf::from("input.pdf"),
            PathBuf::from("output.pdf"),
        );

        let result = job.transition(JobStatus::Completed);

        assert_eq!(
            result,
            Err(JobError::InvalidTransition {
                from: JobStatus::Pending,
                to: JobStatus::Completed,
            })
        );

        assert_eq!(job.status(), JobStatus::Pending);
    }

    #[test]
    fn completed_job_cannot_restart() {
        let mut job = Job::new(
            JobId(5),
            PathBuf::from("input.pdf"),
            PathBuf::from("output.pdf"),
        );

        job.transition(JobStatus::Running).unwrap();
        job.transition(JobStatus::Completed).unwrap();

        assert!(job.transition(JobStatus::Running).is_err());
        assert_eq!(job.status(), JobStatus::Completed);
    }

    #[test]
    fn all_transitions_are_validated() {
        let states = [
            JobStatus::Pending,
            JobStatus::Running,
            JobStatus::Completed,
            JobStatus::Failed,
            JobStatus::Cancelled,
        ];

        for from in states {
            for to in states {
                let mut job = Job::new(
                    JobId(10),
                    PathBuf::from("input.pdf"),
                    PathBuf::from("output.pdf"),
                );

                // Reach the starting state using valid transitions.
                match from {
                    JobStatus::Pending => {}
                    JobStatus::Running => {
                        job.transition(JobStatus::Running).unwrap();
                    }
                    terminal => {
                        job.transition(JobStatus::Running).unwrap();
                        job.transition(terminal).unwrap();
                    }
                }

                let expected_allowed = matches!(
                    (from, to),
                    (JobStatus::Pending, JobStatus::Running)
                        | (JobStatus::Pending, JobStatus::Cancelled)
                        | (JobStatus::Running, JobStatus::Completed)
                        | (JobStatus::Running, JobStatus::Failed)
                        | (JobStatus::Running, JobStatus::Cancelled)
                );

                let result = job.transition(to);

                if expected_allowed {
                    assert!(result.is_ok(), "{from:?} -> {to:?}");
                    assert_eq!(job.status(), to);
                } else {
                    assert_eq!(result, Err(JobError::InvalidTransition { from, to }));
                    assert_eq!(job.status(), from);
                }
            }
        }
    }
}
