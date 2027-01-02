use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sages_protocol::ProtocolError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StsDirective {
    pub port: Option<u16>,
    pub duration_sec: Option<u64>,
    pub preload: bool,
}

pub fn parse(value: &str) -> Option<StsDirective> {
    let mut directive = StsDirective::default();
    let mut recognised = false;
    for item in value.split(',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if item.eq_ignore_ascii_case("preload") {
            directive.preload = true;
            recognised = true;
            continue;
        }
        let (key, val) = match item.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "port" => {
                directive.port = Some(val.trim().parse().ok()?);
                recognised = true;
            }
            "duration" => {
                directive.duration_sec = Some(val.trim().parse().ok()?);
                recognised = true;
            }
            _ => {}
        }
    }
    recognised.then_some(directive)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StsPolicy {
    pub port: Option<u16>,
    pub until_ms: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct StsFile {
    #[serde(default)]
    hosts: HashMap<String, StsPolicy>,
}

pub struct StsStore {
    path: PathBuf,
}

impl StsStore {
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("sts-policies.json"),
        }
    }

    fn load(&self) -> StsFile {
        serde_json::from_slice(&std::fs::read(&self.path).unwrap_or_default()).unwrap_or_default()
    }

    fn save(&self, data: &StsFile) -> Result<(), ProtocolError> {
        let bytes = serde_json::to_vec_pretty(data)
            .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
        crate::config::write_private(&self.path, &bytes)
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    pub fn get(&self, host: &str, now_ms: u64) -> Option<StsPolicy> {
        let policy = *self.load().hosts.get(&host.to_ascii_lowercase())?;
        (policy.until_ms > now_ms).then_some(policy)
    }

    pub fn set(&self, host: &str, policy: StsPolicy) -> Result<(), ProtocolError> {
        let mut data = self.load();
        data.hosts.insert(host.to_ascii_lowercase(), policy);
        self.save(&data)
    }

    pub fn clear(&self, host: &str) -> Result<(), ProtocolError> {
        let mut data = self.load();
        data.hosts.remove(&host.to_ascii_lowercase());
        self.save(&data)
    }
}
