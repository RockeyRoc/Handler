//! Ported from ARTEX (`agent/coverage.go`, `agent/coverage_frontier.go`) + ScopeSentry sync:
//! Bounded Coverage Epochs (max 4 rounds) with explicit `blocked_missing_auth` vs `untested_at_finish`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub const MAX_COVERAGE_EPOCHS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceItemStatus {
    Pending,
    Tested,
    BlockedMissingAuth,
    UntestedAtFinish,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageSurfaceItem {
    pub key: String,
    pub requires_auth: bool,
    pub status: SurfaceItemStatus,
    pub tested_in_epoch: Option<u8>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageSummary {
    pub epochs_completed: u8,
    pub converged: bool,
    pub tested_count: usize,
    pub blocked_missing_auth: Vec<String>,
    pub untested_at_finish: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageEpochTracker {
    pub current_epoch: u8,
    pub max_epochs: u8,
    pub has_auth_session: bool,
    pub items: Vec<CoverageSurfaceItem>,
    pub frozen_queue: Vec<String>,
}

impl CoverageEpochTracker {
    pub fn new(has_auth_session: bool) -> Self {
        Self {
            current_epoch: 0,
            max_epochs: MAX_COVERAGE_EPOCHS,
            has_auth_session,
            items: Vec::new(),
            frozen_queue: Vec::new(),
        }
    }

    pub fn enqueue_surface(&mut self, key: impl Into<String>, requires_auth: bool) {
        let key = key.into();
        if self.items.iter().any(|i| i.key == key) {
            return;
        }
        self.items.push(CoverageSurfaceItem {
            key,
            requires_auth,
            status: SurfaceItemStatus::Pending,
            tested_in_epoch: None,
            note: String::new(),
        });
    }

    /// Freezes the pending surface queue for the next epoch. Returns `None` once converged or capped at 4 epochs.
    pub fn begin_next_epoch(&mut self) -> Option<(u8, Vec<String>)> {
        if self.current_epoch >= self.max_epochs {
            self.finalize_remaining();
            return None;
        }
        let mut queue = Vec::new();
        for item in &mut self.items {
            if item.status == SurfaceItemStatus::Pending {
                if item.requires_auth && !self.has_auth_session {
                    item.status = SurfaceItemStatus::BlockedMissingAuth;
                    item.note = "missing authenticated session".into();
                } else {
                    queue.push(item.key.clone());
                }
            }
        }
        if queue.is_empty() {
            return None;
        }
        self.current_epoch += 1;
        self.frozen_queue = queue.clone();
        Some((self.current_epoch, queue))
    }

    pub fn mark_tested(&mut self, key: &str, note: impl Into<String>) {
        if let Some(item) = self.items.iter_mut().find(|i| i.key == key) {
            item.status = SurfaceItemStatus::Tested;
            item.tested_in_epoch = Some(self.current_epoch);
            item.note = note.into();
        }
    }

    pub fn finalize_remaining(&mut self) {
        for item in &mut self.items {
            if item.status == SurfaceItemStatus::Pending {
                if item.requires_auth && !self.has_auth_session {
                    item.status = SurfaceItemStatus::BlockedMissingAuth;
                } else {
                    item.status = SurfaceItemStatus::UntestedAtFinish;
                }
            }
        }
    }

    pub fn summary(&self) -> CoverageSummary {
        let mut tested = 0usize;
        let mut blocked = Vec::new();
        let mut untested = Vec::new();
        for item in &self.items {
            match item.status {
                SurfaceItemStatus::Tested => tested += 1,
                SurfaceItemStatus::BlockedMissingAuth => blocked.push(item.key.clone()),
                SurfaceItemStatus::UntestedAtFinish | SurfaceItemStatus::Pending => {
                    untested.push(item.key.clone())
                }
            }
        }
        CoverageSummary {
            epochs_completed: self.current_epoch,
            converged: self.current_epoch <= self.max_epochs,
            tested_count: tested,
            blocked_missing_auth: blocked,
            untested_at_finish: untested,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScopeSentryAssetPayload {
    pub project_name: String,
    pub domains: Vec<String>,
    pub subdomains: Vec<String>,
    pub ips: Vec<String>,
    pub urls: Vec<String>,
}

pub fn normalize_scopesentry_assets(payload: &ScopeSentryAssetPayload) -> Vec<String> {
    let mut set = BTreeSet::new();
    for s in payload
        .domains
        .iter()
        .chain(payload.subdomains.iter())
        .chain(payload.ips.iter())
        .chain(payload.urls.iter())
    {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            set.insert(trimmed.to_string());
        }
    }
    set.into_iter().collect()
}
