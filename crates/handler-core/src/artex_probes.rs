//! Ported from ARTEX (`agent/probe_contract.go`, `agent/probe_tools.go`):
//! Deterministic `probe_body_contract` JSON field contract classification and
//! statistical MAD-based `verify_timing` blind delay oracle.

use std::collections::BTreeMap;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FieldContractLabel {
    Required,
    NotRequired,
    TypeValidated,
    Recognized,
    Ignored,
    Rejected,
    Unclear,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldContractRow {
    pub field: String,
    pub original_type: String,
    pub labels: Vec<FieldContractLabel>,
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BodyContractReport {
    pub baseline_status: u16,
    pub fields: Vec<FieldContractRow>,
    pub candidates: Vec<FieldContractRow>,
    pub requests_sent: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeHttpResponse {
    pub status: u16,
    pub body: String,
    pub elapsed_ms: u64,
}

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn is_rejected(base_status: u16, resp: &ProbeHttpResponse, field: &str) -> bool {
    if resp.status == 400 || resp.status == 422 {
        return resp.status != base_status || resp.body.to_ascii_lowercase().contains(&field.to_ascii_lowercase());
    }
    if resp.status < 400 {
        let lower = resp.body.to_ascii_lowercase();
        let mentions = lower.contains(&field.to_ascii_lowercase());
        let error_hint = lower.contains("required")
            || lower.contains("invalid")
            || lower.contains("must be")
            || lower.contains("type error")
            || lower.contains("unknown field");
        return mentions && error_hint;
    }
    false
}

fn contract_alt_values(orig_type: &str) -> Vec<(&'static str, Value)> {
    match orig_type {
        "string" => vec![("number", json!(987654)), ("object", json!({"zq_probe": "1"}))],
        "object" => vec![("string", json!("zq_probe_str")), ("array", json!(["zq_probe"]))],
        _ => vec![("string", json!("zq_probe_str")), ("object", json!({"zq_probe": "1"}))],
    }
}

/// Deterministic JSON body contract prober (ported from ARTEX `probe_body_contract`).
pub fn probe_body_contract_with<F>(
    base_json: &Map<String, Value>,
    candidates: &[String],
    mut send: F,
) -> Result<BodyContractReport, String>
where
    F: FnMut(&Value) -> Result<ProbeHttpResponse, String>,
{
    let base_val = Value::Object(base_json.clone());
    let base_resp = send(&base_val)?;
    let mut requests_sent = 1usize;

    // Random canary control for candidate comparison.
    let mut canary_map = base_json.clone();
    let canary_key = format!("zq_canary_{}", &Uuid::new_v4().to_string()[..6]);
    canary_map.insert(canary_key.clone(), json!("zq_val_ctrl"));
    let control_resp = send(&Value::Object(canary_map))?;
    requests_sent += 1;

    let mut fields = Vec::new();
    for (k, v) in base_json {
        let orig_type = json_type_name(v).to_string();
        let mut labels = Vec::new();
        let mut details = Vec::new();

        let mut removed = base_json.clone();
        removed.remove(k);
        let rem_resp = send(&Value::Object(removed))?;
        requests_sent += 1;
        if is_rejected(base_resp.status, &rem_resp, k) {
            labels.push(FieldContractLabel::Required);
            details.push(format!("removed -> status {}", rem_resp.status));
        } else if rem_resp.status < 400 {
            labels.push(FieldContractLabel::NotRequired);
            details.push(format!("removed -> accepted ({})", rem_resp.status));
        } else {
            labels.push(FieldContractLabel::Unclear);
        }

        if orig_type != "null" {
            let mut refused = 0usize;
            let alts = contract_alt_values(&orig_type);
            for (alt_name, alt_val) in &alts {
                let mut mutated = base_json.clone();
                mutated.insert(k.clone(), alt_val.clone());
                let m_resp = send(&Value::Object(mutated))?;
                requests_sent += 1;
                if is_rejected(base_resp.status, &m_resp, k) {
                    refused += 1;
                    details.push(format!("type:{alt_name} -> rejected ({})", m_resp.status));
                } else {
                    details.push(format!("type:{alt_name} -> status {}", m_resp.status));
                }
            }
            if refused == alts.len() {
                labels.push(FieldContractLabel::TypeValidated);
            }
        }

        fields.push(FieldContractRow {
            field: k.clone(),
            original_type: orig_type,
            labels,
            details,
        });
    }

    let mut cand_rows = Vec::new();
    for cand in candidates {
        let mut labels = Vec::new();
        let mut details = Vec::new();
        let mut diff_hits = 0usize;
        for round in 0..2 {
            let mut m = base_json.clone();
            m.insert(cand.clone(), json!(format!("zq_cand_{round}")));
            let r = send(&Value::Object(m))?;
            requests_sent += 1;
            let same_as_ctrl = r.status == control_resp.status
                && r.body.replace(cand, "").trim() == control_resp.body.replace(&canary_key, "").trim();
            if !same_as_ctrl {
                diff_hits += 1;
            }
            details.push(format!("round {round} -> status {}", r.status));
        }
        if diff_hits == 2 {
            labels.push(FieldContractLabel::Recognized);
        } else {
            labels.push(FieldContractLabel::Ignored);
        }
        cand_rows.push(FieldContractRow {
            field: cand.clone(),
            original_type: "candidate".into(),
            labels,
            details,
        });
    }

    Ok(BodyContractReport {
        baseline_status: base_resp.status,
        fields,
        candidates: cand_rows,
        requests_sent,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TimingVerdictKind {
    Confirmed,
    Noisy,
    NotDelayed,
    Inconclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingVerificationReport {
    pub verdict: TimingVerdictKind,
    pub reason: String,
    pub target_delay_ms: f64,
    pub baseline_median_ms: f64,
    pub baseline_mad_ms: f64,
    pub payload_median_ms: f64,
    pub observed_gain_ms: f64,
    pub detectable_delay_ms: f64,
    pub baseline_samples_ms: Vec<f64>,
    pub payload_samples_ms: Vec<f64>,
}

fn median_f64(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut s = values.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let mid = s.len() / 2;
    if s.len() % 2 == 1 {
        s[mid]
    } else {
        (s[mid - 1] + s[mid]) / 2.0
    }
}

fn mad_f64(values: &[f64], med: f64) -> f64 {
    let devs: Vec<f64> = values.iter().map(|v| (v - med).abs()).collect();
    median_f64(&devs)
}

/// Evaluates interleaved baseline vs payload latency samples using robust median + MAD statistics.
/// Formula: `detectable_delay_ms = max(3 * 1.4826 * MAD_b, 400.0)`.
pub fn evaluate_timing_samples(
    baseline_samples_ms: &[f64],
    payload_samples_ms: &[f64],
    expected_delay_ms: f64,
) -> TimingVerificationReport {
    let mb = median_f64(baseline_samples_ms);
    let mad_b = mad_f64(baseline_samples_ms, mb);
    let mp = median_f64(payload_samples_ms);
    let mad_p = mad_f64(payload_samples_ms, mp);
    let detectable = (3.0 * 1.4826 * mad_b).max(400.0);
    let gain = mp - mb;
    let payload_noise = 3.0 * 1.4826 * mad_p;

    let (verdict, reason) = if baseline_samples_ms.len() < 3 || payload_samples_ms.len() < 3 {
        (TimingVerdictKind::Inconclusive, "insufficient interleaved samples (need >= 3)".into())
    } else if detectable >= expected_delay_ms * 0.8 || payload_noise >= expected_delay_ms * 0.8 {
        (
            TimingVerdictKind::Noisy,
            format!(
                "high jitter rejected: detectable_delay_ms={detectable:.1}ms, payload_noise={payload_noise:.1}ms vs expected={expected_delay_ms:.1}ms"
            ),
        )
    } else if gain >= expected_delay_ms * 0.8 && gain >= detectable {
        let min_delayed = payload_samples_ms.iter().copied().fold(f64::INFINITY, f64::min);
        if min_delayed - mb >= expected_delay_ms * 0.55 {
            (
                TimingVerdictKind::Confirmed,
                format!(
                    "consistent delay confirmed: baseline median={mb:.1}ms (MAD={mad_b:.1}ms), payload median={mp:.1}ms (+{gain:.1}ms >= detectable {detectable:.1}ms)"
                ),
            )
        } else {
            (
                TimingVerdictKind::Inconclusive,
                format!("not every payload sample was delayed (min_gain={:.1}ms)", min_delayed - mb),
            )
        }
    } else {
        (
            TimingVerdictKind::NotDelayed,
            format!("observed gain {gain:.1}ms below threshold {:.1}ms", expected_delay_ms * 0.8),
        )
    };

    TimingVerificationReport {
        verdict,
        reason,
        target_delay_ms: expected_delay_ms,
        baseline_median_ms: mb,
        baseline_mad_ms: mad_b,
        payload_median_ms: mp,
        observed_gain_ms: gain,
        detectable_delay_ms: detectable,
        baseline_samples_ms: baseline_samples_ms.to_vec(),
        payload_samples_ms: payload_samples_ms.to_vec(),
    }
}

/// Runs interleaved HTTP baseline & payload measurements for `verify_timing`.
pub async fn verify_timing_http(
    client: &reqwest::Client,
    baseline_url: &str,
    payload_url: &str,
    headers: &BTreeMap<String, String>,
    delay_ms: u64,
    samples: usize,
) -> Result<TimingVerificationReport, String> {
    let n = samples.clamp(3, 15);
    let mut base_ms = Vec::with_capacity(n);
    let mut pay_ms = Vec::with_capacity(n);
    for _ in 0..n {
        let mut req_b = client.get(baseline_url);
        for (k, v) in headers {
            req_b = req_b.header(k, v);
        }
        let t0 = Instant::now();
        req_b.send().await.map_err(|e| format!("baseline request failed: {e}"))?;
        base_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

        let mut req_p = client.get(payload_url);
        for (k, v) in headers {
            req_p = req_p.header(k, v);
        }
        let t1 = Instant::now();
        req_p.send().await.map_err(|e| format!("payload request failed: {e}"))?;
        pay_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(evaluate_timing_samples(&base_ms, &pay_ms, delay_ms as f64))
}
