use crate::common::model::{Action, JobId, Phase, Placement};

/// the machine's deployment slots: at most one running job, and the jobs that
/// wait behind it. a waiting job without a running one cannot exist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lane {
    #[default]
    Idle,
    Busy {
        running: JobId,
        waiting: Waiting,
    },
}

/// the jobs in line: at most one that deploys and one that only builds. a
/// build leaves the machine as it is, so it is no substitute for a deployment
/// that waits, nor the other way around.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    pub deployment: Option<JobId>,
    pub build: Option<JobId>,
}

impl Waiting {
    /// the job that runs next: a deployment goes before a build
    pub const fn first(self) -> Option<JobId> {
        match self.deployment {
            Some(job) => Some(job),
            None => self.build,
        }
    }

    pub fn holds(self, job: JobId) -> bool {
        self.deployment == Some(job) || self.build == Some(job)
    }

    /// puts a job in line and returns the older one of its kind it replaces
    pub const fn put(&mut self, job: JobId, action: Action) -> Option<JobId> {
        match action.deploys() {
            true => self.deployment.replace(job),
            false => self.build.replace(job),
        }
    }

    /// takes a job out of line
    pub fn remove(&mut self, job: JobId) -> bool {
        let held = self.holds(job);
        self.deployment = self.deployment.filter(|&waiting| waiting != job);
        self.build = self.build.filter(|&waiting| waiting != job);
        held
    }
}

/// what admitting a job asks of the engine besides recording its placement
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub placement: Placement,
    /// start this job's runner now
    pub start: Option<JobId>,
    /// the queued job of its kind that the new one replaced, to close as
    /// superseded
    pub replaced: Option<JobId>,
    /// the running job to stop because the new one preempts it
    pub preempt: Option<JobId>,
}

impl Lane {
    pub const fn running(self) -> Option<JobId> {
        match self {
            Self::Idle => None,
            Self::Busy { running, .. } => Some(running),
        }
    }

    pub fn waiting(self) -> Waiting {
        match self {
            Self::Idle => Waiting::default(),
            Self::Busy { waiting, .. } => waiting,
        }
    }

    /// places a new job. the newest deployment is what the machine should do
    /// next: it replaces an older one that waited, as a build replaces an older
    /// build. with `now` an order also stops a running job that has not started
    /// activating.
    pub fn admit(
        &mut self,
        job: JobId,
        action: Action,
        now: bool,
        running_phase: Option<Phase>,
    ) -> Admitted {
        match self {
            Self::Idle => {
                *self = Self::Busy {
                    running: job,
                    waiting: Waiting::default(),
                };
                Admitted {
                    placement: Placement::Started,
                    start: Some(job),
                    replaced: None,
                    preempt: None,
                }
            }
            Self::Busy { running, waiting } => {
                let running = *running;
                let replaced = waiting.put(job, action);

                let preemptible = now && running_phase.is_none_or(Phase::is_cancellable);
                Admitted {
                    placement: match preemptible {
                        true => Placement::Preempted { replaced: running },
                        false => Placement::Queued {
                            behind: running,
                            replaced,
                        },
                    },
                    start: None,
                    replaced,
                    preempt: preemptible.then_some(running),
                }
            }
        }
    }

    /// the running job finished; returns the first waiting job, which runs now
    pub fn finish(&mut self, job: JobId) -> Option<JobId> {
        let Self::Busy { running, waiting } = self else {
            return None;
        };
        if *running != job {
            return None;
        }

        let next = waiting.first();
        match next {
            Some(next) => {
                waiting.remove(next);
                *running = next;
            }
            None => *self = Self::Idle,
        }
        next
    }

    /// takes a waiting job out of line
    pub fn withdraw(&mut self, job: JobId) -> bool {
        match self {
            Self::Idle => false,
            Self::Busy { waiting, .. } => waiting.remove(job),
        }
    }
}
