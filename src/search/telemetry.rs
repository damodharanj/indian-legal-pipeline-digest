use crate::search::indexer::SearchResult;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PilotHitSummary {
    pub act: String,
    pub section: String,
    pub score: f64,
    pub law_status: Option<String>,
    pub glossary_hit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PilotQueryLog {
    pub timestamp: u64,
    pub query: String,
    pub latency_ms: f64,
    pub top_k: Vec<PilotHitSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PilotFeedbackInput {
    pub query: String,
    pub category: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub expected_act: Option<String>,
    #[serde(default)]
    pub expected_section: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PilotFeedbackRecord {
    pub timestamp: u64,
    pub query: String,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_act: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_section: Option<String>,
}

pub fn is_valid_feedback_category(cat: &str) -> bool {
    matches!(
        cat,
        "correct" | "wrong_section" | "repealed_law" | "missing_act" | "other"
    )
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn log_pilot_query_if_enabled(query: &str, latency_ms: f64, results: &[SearchResult]) {
    let enabled = std::env::var("PILOT_TELEMETRY")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if !enabled {
        return;
    }
    let path = std::env::var("PILOT_TELEMETRY_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data/pilot_queries.jsonl"));

    let record = PilotQueryLog {
        timestamp: unix_timestamp_secs(),
        query: query.to_string(),
        latency_ms: (latency_ms * 100.0).round() / 100.0,
        top_k: results
            .iter()
            .map(|r| PilotHitSummary {
                act: r.act_id.clone(),
                section: r.section_number.clone(),
                score: r.score,
                law_status: r.law_status.clone(),
                glossary_hit: r
                    .retrieval_signals
                    .as_ref()
                    .and_then(|s| s.glossary_hit.clone()),
            })
            .collect(),
    };
    let _ = append_jsonl(&path, &record);
}

pub fn record_pilot_feedback(input: PilotFeedbackInput) -> Result<PilotFeedbackRecord, String> {
    if input.query.trim().is_empty() {
        return Err("query must not be empty".to_string());
    }
    if !is_valid_feedback_category(&input.category) {
        return Err(
            "category must be one of: correct, wrong_section, repealed_law, missing_act, other"
                .to_string(),
        );
    }
    let path = std::env::var("PILOT_FEEDBACK_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data/pilot_feedback.jsonl"));

    let record = PilotFeedbackRecord {
        timestamp: unix_timestamp_secs(),
        query: input.query.trim().to_string(),
        category: input.category,
        note: input.note,
        expected_act: input.expected_act,
        expected_section: input.expected_section,
    };
    append_jsonl(&path, &record).map_err(|e| format!("Failed to write feedback: {}", e))?;
    Ok(record)
}

fn append_jsonl<T: Serialize>(path: &PathBuf, item: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(item).unwrap_or_else(|_| "{}".to_string());
    writeln!(file, "{}", line)?;
    Ok(())
}
