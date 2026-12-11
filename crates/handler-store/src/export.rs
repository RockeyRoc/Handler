use std::fs;
use std::path::{Path, PathBuf};

use handler_core::{GraphNode, NodeType, ResearchGraph, VerdictStatus};

use crate::error::{StoreError, StoreResult};

/// Exports a `ResearchGraph` as a valid Mermaid `flowchart TD` diagram.
pub fn export_mermaid(graph: &ResearchGraph) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "%% Handler Run: {} | Target: {}\n",
        sanitize_comment(&graph.run.id),
        sanitize_comment(&graph.run.target)
    ));
    out.push_str("flowchart TD\n");

    for node in &graph.nodes {
        let mid = mermaid_id(&node.id);
        let label = format_node_label(node);
        let decl = format_node_shape(node.node_type, &mid, &label);
        out.push_str("    ");
        out.push_str(&decl);
        out.push('\n');

        if let Some(status) = node.verdict_status {
            out.push_str(&format!("    class {mid} {}\n", status.as_str()));
        }
        if node.is_stale {
            out.push_str(&format!("    class {mid} stale\n"));
        } else if node.node_type == NodeType::Capability {
            out.push_str(&format!("    class {mid} capability\n"));
        }
    }

    for edge in &graph.edges {
        let from = mermaid_id(&edge.from_node);
        let to = mermaid_id(&edge.to_node);
        let rel = edge.relation.as_str();
        out.push_str(&format!("    {from} -->|\"{rel}\"| {to}\n"));
    }

    out.push_str(
        "    classDef confirmed fill:#134e4a,stroke:#2dd4bf,color:#f0fdfa,stroke-width:2px\n",
    );
    out.push_str(
        "    classDef needs_verify fill:#78350f,stroke:#fbbf24,color:#fffbeb,stroke-width:2px\n",
    );
    out.push_str(
        "    classDef rejected fill:#7f1d1d,stroke:#f87171,color:#fef2f2,stroke-dasharray: 4 2\n",
    );
    out.push_str(
        "    classDef stale fill:#713f12,stroke:#eab308,color:#fef9c3,stroke-dasharray: 6 3,stroke-width:2px\n",
    );
    out.push_str(
        "    classDef capability fill:#312e81,stroke:#818cf8,color:#eef2ff,stroke-width:2px\n",
    );

    out
}

/// Serializes a `ResearchGraph` to pretty-printed JSON.
pub fn export_json(graph: &ResearchGraph) -> StoreResult<String> {
    Ok(serde_json::to_string_pretty(graph)?)
}

/// Writes `flow.mmd` and `flow.json` into `reports_dir`.
pub fn write_exports(graph: &ResearchGraph, reports_dir: &Path) -> StoreResult<(PathBuf, PathBuf)> {
    fs::create_dir_all(reports_dir).map_err(|source| StoreError::Io {
        path: reports_dir.to_path_buf(),
        source,
    })?;

    let mmd_path = reports_dir.join("flow.mmd");
    let json_path = reports_dir.join("flow.json");

    let mmd = export_mermaid(graph);
    let json = export_json(graph)?;

    fs::write(&mmd_path, mmd).map_err(|source| StoreError::Io {
        path: mmd_path.clone(),
        source,
    })?;
    fs::write(&json_path, json).map_err(|source| StoreError::Io {
        path: json_path.clone(),
        source,
    })?;

    Ok((mmd_path, json_path))
}

fn mermaid_id(raw: &str) -> String {
    let mut sanitized = String::with_capacity(raw.len() + 2);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            sanitized.push(ch);
        } else {
            sanitized.push('_');
        }
    }
    if sanitized.is_empty()
        || sanitized
            .chars()
            .next()
            .is_some_and(|c| !c.is_ascii_alphabetic())
    {
        format!("n_{sanitized}")
    } else {
        sanitized
    }
}

fn escape_mermaid_label(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "")
        .replace('\n', " ")
}

fn sanitize_comment(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ")
}

fn format_node_label(node: &GraphNode) -> String {
    let badge = match node.verdict_status {
        Some(VerdictStatus::Confirmed) => match node.confidence {
            Some(c) => format!(" [CONFIRMED {:.2}]", c),
            None => " [CONFIRMED]".to_string(),
        },
        Some(VerdictStatus::NeedsVerify) => match node.confidence {
            Some(c) => format!(" [NEEDS_VERIFY {:.2}]", c),
            None => " [NEEDS_VERIFY]".to_string(),
        },
        Some(VerdictStatus::Rejected) => " [REJECTED]".to_string(),
        None => String::new(),
    };
    let stale_tag = if node.is_stale { " [STALE]" } else { "" };
    let raw = format!(
        "[{}] {}{}{}",
        node.node_type.as_str(),
        node.title,
        badge,
        stale_tag
    );
    escape_mermaid_label(&raw)
}

fn format_node_shape(node_type: NodeType, id: &str, label: &str) -> String {
    match node_type {
        NodeType::Hypothesis => format!("{id}([\"{label}\"])"),
        NodeType::MicroTask => format!("{id}[\"{label}\"]"),
        NodeType::Action => format!("{id}[[\"{label}\"]]"),
        NodeType::Evidence => format!("{id}[(\"{label}\")]"),
        NodeType::Verdict => format!("{id}{{\"{label}\"}}"),
        NodeType::Lesson => format!("{id}((\"{label}\"))"),
        NodeType::Capability => format!("{id}{{{{\"{label}\"}}}}"),
        NodeType::Surface => format!("{id}[/\"{label}\"/]"),
        NodeType::Finding => format!("{id}(((\"{label}\")))"),
    }
}
