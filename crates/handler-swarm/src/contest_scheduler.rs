//! Deterministic Competition Scheduler (`ContestScheduler`, v0.7.1).
//!
//! Features:
//! - Phase-aware dynamic priority queue:
//!   - `0..45 min`: fast sweep on low-effort high-ROI challenges for baseline score.
//!   - `>= 45 min`: re-rank by `score * (remaining_flags / total_flags)` and enforce
//!     hard slot locking (2 slots reserved for highest-score unsolved multi-flag chains,
//!     1 slot reserved for reverse/firmware track).
//! - Container lifecycle supervision:
//!   - Automatic `close_container()` release hook on AC or circuit-break.
//!   - Instance identity guard `(challenge_id, ip, title_hash)` against dynamic IP drift.
//!   - Auto-rebuild (`stop -> start`) after 3 consecutive HTTP 500 / connection refused errors.
//! - Tiered stall circuit breaker:
//!   - Web/Mock challenges suspend after 12–15 consecutive zero-entropy probes.
//!   - High-score multi-flag chains reset the counter on each new milestone.
//! - Local brute-force hard timeout cap (`<= 30s`).
//! - Triage scoring-paradigm classifier (`TraditionalFlag`, `EvasionImpl`, `MultiHopNetwork`,
//!   `FirmwareMcuReverse`, `AiSecurity`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

/// Hard cap for local wordlist / brute-force command timeouts in seconds.
pub const MAX_LOCAL_BRUTE_TIMEOUT_SECS: u64 = 30;

/// Default phase transition threshold (45 minutes).
pub const PHASE_LOCK_THRESHOLD_SECS: u64 = 45 * 60;

/// Default consecutive 500/connection-refused threshold triggering instance rebuild.
pub const DEFAULT_REBUILD_ERROR_THRESHOLD: u32 = 3;

/// Default zero-entropy probe threshold for standard Web/Mock circuit breaking.
pub const DEFAULT_WEB_STALL_THRESHOLD: u32 = 15;

/// Recognized challenge scoring paradigm from Stage 1 Triage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChallengeParadigm {
    TraditionalFlag,
    EvasionImpl,
    MultiHopNetwork,
    FirmwareMcuReverse,
    AiSecurity,
}

impl ChallengeParadigm {
    pub fn classify(category: &str, title: &str, description: &str) -> Self {
        let cat = category.trim().to_ascii_lowercase();
        let hay = format!("{} {} {}", cat, title.to_ascii_lowercase(), description.to_ascii_lowercase());
        if cat == "ai" || hay.contains("prompt injection") || hay.contains("llm") || hay.contains("jailbreak") {
            Self::AiSecurity
        } else if hay.contains("firmware") || hay.contains("mcu") || hay.contains("stm32") || hay.contains("arm cortex") || hay.contains("iot") {
            Self::FirmwareMcuReverse
        } else if hay.contains("pivot") || hay.contains("intranet") || hay.contains("lateral") || hay.contains("multi-hop") || hay.contains("内网") || hay.contains("跳板") {
            Self::MultiHopNetwork
        } else if hay.contains("evasion") || hay.contains("bypass waf") || hay.contains("adversarial") || hay.contains("对抗") || hay.contains("规避") {
            Self::EvasionImpl
        } else {
            Self::TraditionalFlag
        }
    }
}

/// Lifecycle state of a scheduled challenge item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduledTaskState {
    Queued,
    Running,
    Solved,
    Suspended,
}

/// Verified binding guarding against dynamic container IP reuse across challenges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceIdentity {
    pub challenge_id: String,
    pub ip: String,
    pub title_hash: u64,
}

impl InstanceIdentity {
    pub fn compute_title_hash(title: &str) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in title.trim().to_ascii_lowercase().as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    pub fn new(challenge_id: &str, ip: &str, title: &str) -> Self {
        Self {
            challenge_id: challenge_id.to_string(),
            ip: ip.trim().to_string(),
            title_hash: Self::compute_title_hash(title),
        }
    }

    pub fn matches(&self, other: &Self) -> bool {
        self.challenge_id == other.challenge_id
            && self.ip == other.ip
            && self.title_hash == other.title_hash
    }
}

/// Tracked challenge entry managed by `ContestScheduler`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledChallenge {
    pub challenge_id: String,
    pub title: String,
    pub category: String,
    pub score: u32,
    pub total_flags: usize,
    pub solved_flags: usize,
    pub estimated_difficulty: u8, // 1 = easy, 5 = hard
    pub paradigm: ChallengeParadigm,
    pub state: ScheduledTaskState,
    pub active_identity: Option<InstanceIdentity>,
    pub consecutive_5xx_or_refused: u32,
    pub consecutive_no_entropy: u32,
    pub stall_threshold: u32,
}

impl ScheduledChallenge {
    pub fn remaining_flags(&self) -> usize {
        self.total_flags.saturating_sub(self.solved_flags)
    }

    pub fn is_multi_flag_chain(&self) -> bool {
        self.total_flags >= 2 || self.paradigm == ChallengeParadigm::MultiHopNetwork
    }

    pub fn is_reverse_or_firmware(&self) -> bool {
        let cat = self.category.to_ascii_lowercase();
        matches!(cat.as_str(), "reverse" | "re")
            || self.paradigm == ChallengeParadigm::FirmwareMcuReverse
    }

    /// Computes dynamic effective remaining score: `score * (remaining_flags / total_flags)`.
    pub fn effective_remaining_score(&self) -> f64 {
        let total = self.total_flags.max(1) as f64;
        let rem = self.remaining_flags() as f64;
        (self.score as f64) * (rem / total)
    }
}

/// Outcome returned when recording an HTTP/probe health signal on a running container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContainerHealthAction {
    Healthy,
    RebuildRequired {
        challenge_id: String,
        consecutive_errors: u32,
    },
}

/// Outcome returned when recording progress entropy on a running challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntropyCheckAction {
    Continue { consecutive_no_entropy: u32 },
    CircuitBreakSuspend {
        challenge_id: String,
        close_container: bool,
        reason: String,
    },
}

/// Deterministic container lifecycle action emitted by `ContestScheduler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotReleaseAction {
    pub challenge_id: String,
    pub reason: String,
    pub should_close_container: bool,
}

/// Deterministic competition scheduler managing 3 concurrent container slots.
#[derive(Debug, Clone)]
pub struct ContestScheduler {
    pub max_slots: usize,
    pub chain_reserved_slots: usize,
    pub reverse_reserved_slots: usize,
    pub phase_lock_secs: u64,
    pub rebuild_error_threshold: u32,
    pub web_stall_threshold: u32,
    challenges: BTreeMap<String, ScheduledChallenge>,
    ip_owners: HashMap<String, InstanceIdentity>,
    pub pending_close_queue: Vec<SlotReleaseAction>,
}

impl Default for ContestScheduler {
    fn default() -> Self {
        Self::new(3)
    }
}

impl ContestScheduler {
    pub fn new(max_slots: usize) -> Self {
        let capped = max_slots.max(1);
        Self {
            max_slots: capped,
            chain_reserved_slots: if capped >= 3 { 2 } else { 1 },
            reverse_reserved_slots: usize::from(capped >= 3),
            phase_lock_secs: PHASE_LOCK_THRESHOLD_SECS,
            rebuild_error_threshold: DEFAULT_REBUILD_ERROR_THRESHOLD,
            web_stall_threshold: DEFAULT_WEB_STALL_THRESHOLD,
            challenges: BTreeMap::new(),
            ip_owners: HashMap::new(),
            pending_close_queue: Vec::new(),
        }
    }

    pub fn register_challenge(
        &mut self,
        challenge_id: impl Into<String>,
        title: impl Into<String>,
        category: impl Into<String>,
        score: u32,
        total_flags: usize,
        estimated_difficulty: u8,
        description: &str,
    ) {
        let id = challenge_id.into();
        let title_s = title.into();
        let cat_s = category.into();
        let paradigm = ChallengeParadigm::classify(&cat_s, &title_s, description);
        let stall_threshold = if total_flags >= 2 || paradigm == ChallengeParadigm::MultiHopNetwork {
            self.web_stall_threshold.saturating_mul(2)
        } else {
            self.web_stall_threshold
        };
        self.challenges.insert(
            id.clone(),
            ScheduledChallenge {
                challenge_id: id,
                title: title_s,
                category: cat_s,
                score,
                total_flags: total_flags.max(1),
                solved_flags: 0,
                estimated_difficulty: estimated_difficulty.clamp(1, 5),
                paradigm,
                state: ScheduledTaskState::Queued,
                active_identity: None,
                consecutive_5xx_or_refused: 0,
                consecutive_no_entropy: 0,
                stall_threshold,
            },
        );
    }

    pub fn get(&self, challenge_id: &str) -> Option<&ScheduledChallenge> {
        self.challenges.get(challenge_id)
    }

    pub fn active_count(&self) -> usize {
        self.challenges
            .values()
            .filter(|c| c.state == ScheduledTaskState::Running)
            .count()
    }

    /// Selects the next challenges to schedule into the available slots for `elapsed_secs`.
    /// - `elapsed_secs < 45m`: prioritize easy high-ROI items (`score / difficulty`).
    /// - `elapsed_secs >= 45m`: rank by `effective_remaining_score`, hard-locking up to
    ///   2 slots for highest-score unsolved multi-flag chains and 1 slot for reverse/firmware.
    pub fn plan_slots(&self, elapsed_secs: u64) -> Vec<String> {
        let mut candidates: Vec<&ScheduledChallenge> = self
            .challenges
            .values()
            .filter(|c| {
                matches!(c.state, ScheduledTaskState::Queued | ScheduledTaskState::Running)
                    && c.remaining_flags() > 0
            })
            .collect();

        if elapsed_secs < self.phase_lock_secs {
            candidates.sort_by(|a, b| {
                let roi_a = a.effective_remaining_score() / (a.estimated_difficulty.max(1) as f64);
                let roi_b = b.effective_remaining_score() / (b.estimated_difficulty.max(1) as f64);
                roi_b
                    .partial_cmp(&roi_a)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.score.cmp(&a.score))
                    .then_with(|| a.challenge_id.cmp(&b.challenge_id))
            });
            return candidates
                .into_iter()
                .take(self.max_slots)
                .map(|c| c.challenge_id.clone())
                .collect();
        }

        // >= 45 minutes: hard slot reservation
        candidates.sort_by(|a, b| {
            b.effective_remaining_score()
                .partial_cmp(&a.effective_remaining_score())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.score.cmp(&a.score))
                .then_with(|| a.challenge_id.cmp(&b.challenge_id))
        });

        let mut picked: Vec<String> = Vec::with_capacity(self.max_slots);

        // Lock up to 2 slots for highest-score multi-flag chains
        for c in &candidates {
            if picked.len() >= self.chain_reserved_slots.min(self.max_slots) {
                break;
            }
            if c.is_multi_flag_chain() && !picked.contains(&c.challenge_id) {
                picked.push(c.challenge_id.clone());
            }
        }

        // Lock 1 slot for reverse/firmware window
        let mut rev_picked = 0usize;
        for c in &candidates {
            if picked.len() >= self.max_slots || rev_picked >= self.reverse_reserved_slots {
                break;
            }
            if c.is_reverse_or_firmware() && !picked.contains(&c.challenge_id) {
                picked.push(c.challenge_id.clone());
                rev_picked += 1;
            }
        }

        // Fill any remaining capacity by dynamic remaining score
        for c in &candidates {
            if picked.len() >= self.max_slots {
                break;
            }
            if !picked.contains(&c.challenge_id) {
                picked.push(c.challenge_id.clone());
            }
        }

        picked
    }

    /// Binds a newly started container instance and validates `(challenge_id, ip, title_hash)`
    /// to detect floating/recycled IP collisions.
    pub fn bind_instance(
        &mut self,
        challenge_id: &str,
        ip: &str,
        observed_title: &str,
    ) -> Result<InstanceIdentity, String> {
        let Some(ch) = self.challenges.get(challenge_id) else {
            return Err(format!("unknown challenge_id: {challenge_id}"));
        };
        let expected_hash = InstanceIdentity::compute_title_hash(&ch.title);
        let observed_hash = InstanceIdentity::compute_title_hash(observed_title);
        if expected_hash != observed_hash {
            return Err(format!(
                "title_hash mismatch for {challenge_id} on {ip}: expected `{}` got `{observed_title}`",
                ch.title
            ));
        }
        let identity = InstanceIdentity::new(challenge_id, ip, &ch.title);
        if let Some(prev) = self.ip_owners.get(ip) {
            if prev.challenge_id != challenge_id {
                return Err(format!(
                    "floating IP collision on {ip}: currently bound to `{}` instead of `{challenge_id}`",
                    prev.challenge_id
                ));
            }
        }
        self.ip_owners.insert(ip.trim().to_string(), identity.clone());
        if let Some(ch_mut) = self.challenges.get_mut(challenge_id) {
            ch_mut.active_identity = Some(identity.clone());
            ch_mut.state = ScheduledTaskState::Running;
            ch_mut.consecutive_5xx_or_refused = 0;
        }
        Ok(identity)
    }

    /// Verifies that an incoming response still belongs to the expected `(challenge_id, ip, title_hash)`.
    pub fn verify_instance_identity(&self, challenge_id: &str, ip: &str, observed_title: &str) -> bool {
        let Some(ch) = self.challenges.get(challenge_id) else {
            return false;
        };
        let Some(ref bound) = ch.active_identity else {
            return false;
        };
        let cur = InstanceIdentity::new(challenge_id, ip, observed_title);
        bound.matches(&cur)
    }

    /// Tracks consecutive HTTP 500 or connection-refused errors and triggers auto-rebuild at 3.
    pub fn record_container_health(
        &mut self,
        challenge_id: &str,
        http_status: Option<u16>,
        connection_refused: bool,
    ) -> ContainerHealthAction {
        let Some(ch) = self.challenges.get_mut(challenge_id) else {
            return ContainerHealthAction::Healthy;
        };
        let is_bad = connection_refused || http_status.is_some_and(|s| s >= 500);
        if is_bad {
            ch.consecutive_5xx_or_refused = ch.consecutive_5xx_or_refused.saturating_add(1);
            if ch.consecutive_5xx_or_refused >= self.rebuild_error_threshold {
                let count = ch.consecutive_5xx_or_refused;
                ch.consecutive_5xx_or_refused = 0;
                return ContainerHealthAction::RebuildRequired {
                    challenge_id: challenge_id.to_string(),
                    consecutive_errors: count,
                };
            }
        } else {
            ch.consecutive_5xx_or_refused = 0;
        }
        ContainerHealthAction::Healthy
    }

    /// Records a probe step's novelty signal (`new_route || new_status || entropy_gained`).
    /// Suspends stalled challenges and queues `close_container()` automatically.
    pub fn record_probe_entropy(
        &mut self,
        challenge_id: &str,
        has_new_info: bool,
        milestone_reached: bool,
    ) -> EntropyCheckAction {
        let Some(ch) = self.challenges.get_mut(challenge_id) else {
            return EntropyCheckAction::Continue {
                consecutive_no_entropy: 0,
            };
        };
        if has_new_info || milestone_reached {
            ch.consecutive_no_entropy = 0;
            return EntropyCheckAction::Continue {
                consecutive_no_entropy: 0,
            };
        }
        ch.consecutive_no_entropy = ch.consecutive_no_entropy.saturating_add(1);
        if ch.consecutive_no_entropy >= ch.stall_threshold {
            let reason = format!(
                "circuit-broken after {} consecutive zero-entropy probes",
                ch.consecutive_no_entropy
            );
            ch.state = ScheduledTaskState::Suspended;
            if let Some(id) = ch.active_identity.take() {
                self.ip_owners.remove(&id.ip);
            }
            self.pending_close_queue.push(SlotReleaseAction {
                challenge_id: challenge_id.to_string(),
                reason: reason.clone(),
                should_close_container: true,
            });
            return EntropyCheckAction::CircuitBreakSuspend {
                challenge_id: challenge_id.to_string(),
                close_container: true,
                reason,
            };
        }
        EntropyCheckAction::Continue {
            consecutive_no_entropy: ch.consecutive_no_entropy,
        }
    }

    /// Records a verified flag acceptance; when all flags are solved, releases the container slot automatically.
    pub fn record_flag_accepted(&mut self, challenge_id: &str) -> Option<SlotReleaseAction> {
        let ch = self.challenges.get_mut(challenge_id)?;
        ch.solved_flags = ch.solved_flags.saturating_add(1).min(ch.total_flags);
        ch.consecutive_no_entropy = 0; // milestone resets stall counter
        if ch.solved_flags >= ch.total_flags {
            ch.state = ScheduledTaskState::Solved;
            if let Some(id) = ch.active_identity.take() {
                self.ip_owners.remove(&id.ip);
            }
            let action = SlotReleaseAction {
                challenge_id: challenge_id.to_string(),
                reason: "all flags verified (AC)".to_string(),
                should_close_container: true,
            };
            self.pending_close_queue.push(action.clone());
            return Some(action);
        }
        None
    }

    /// Clamps local brute-force / dictionary commands strictly to `<= 30s`.
    pub fn effective_command_timeout(command: &str, requested_secs: u64) -> u64 {
        let low = command.to_ascii_lowercase();
        let is_local_brute = low.contains("rockyou")
            || low.contains("hashcat")
            || low.contains("john ")
            || low.contains("hydra ")
            || low.contains("ffuf ")
            || low.contains("gobuster ");
        if is_local_brute {
            requested_secs.min(MAX_LOCAL_BRUTE_TIMEOUT_SECS).max(1)
        } else {
            requested_secs.max(1)
        }
    }

    /// Drains queued automatic `close_container()` release actions.
    pub fn drain_pending_closes(&mut self) -> Vec<SlotReleaseAction> {
        std::mem::take(&mut self.pending_close_queue)
    }
}
