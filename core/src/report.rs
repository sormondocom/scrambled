use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::device::DeviceInfo;
use crate::method::{Standard, WipeMethod};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WipeReport {
    pub device: DeviceInfo,
    pub method: WipeMethod,
    pub standards_claimed: Vec<Standard>,
    pub started_unix: u64,
    pub finished_unix: u64,
    pub verified: bool,
    pub success: bool,
    pub notes: Vec<String>,
}

impl WipeReport {
    pub fn new(device: DeviceInfo, method: WipeMethod, started_unix: u64) -> Self {
        let standards_claimed = method.satisfies().to_vec();
        Self {
            device,
            method,
            standards_claimed,
            started_unix,
            finished_unix: started_unix,
            verified: false,
            success: false,
            notes: Vec::new(),
        }
    }

    pub fn finish(&mut self, success: bool, verified: bool) {
        self.finished_unix = now_unix();
        self.success = success;
        self.verified = verified;
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
