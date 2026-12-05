use serde::{Deserialize, Serialize};

use crate::device::DeviceInfo;
use crate::method::WipeMethod;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JobState {
    Pending,
    Running { progress: f32 },
    Paused { progress: f32 },
    Completed,
    Failed { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WipeJob {
    pub device: DeviceInfo,
    pub method: WipeMethod,
    pub state: JobState,
}

impl WipeJob {
    pub fn new(device: DeviceInfo, method: WipeMethod) -> Self {
        Self {
            device,
            method,
            state: JobState::Pending,
        }
    }
}

/// Holds a batch of wipe jobs (e.g. several drives wiped in one run) so a
/// checkpoint can be written between devices and a crashed/power-lost run
/// can resume instead of restarting every drive from zero.
#[derive(Debug, Default)]
pub struct JobQueue {
    pub jobs: Vec<WipeJob>,
}

impl JobQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, job: WipeJob) {
        self.jobs.push(job);
    }

    pub fn pending(&self) -> impl Iterator<Item = &WipeJob> {
        self.jobs.iter().filter(|j| j.state == JobState::Pending)
    }
}
