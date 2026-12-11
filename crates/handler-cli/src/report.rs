use std::fs;
use std::path::{Path, PathBuf};

use handler_core::{ResearchGraph, VerdictStatus};
use handler_store::{export_mermaid, write_exports};

/// Paths to all exported report artifacts inside `<workspace>/reports/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportArtifacts {
    pub mermaid_path: PathBuf,
    pub json_path: PathBuf,
    pub writeup_path: PathBuf,
}

/// Renders a structured Markdown writeup summarizing confirmed findings and the research graph.
pub fn generate_writeup_markdown(graph: &ResearchGraph) -> String {
    let mut out = String::new();
    out.push_str("# Handler v0.5 Assessment Writeup\n\n");
    out.push_str("## Run Metadata\n\n");
    out.push_str(&format!("- **Run ID**: `{}`\n", graph.run.id));
    out.push_str(&format!("- **Target**: `{}`\n", graph.run.target));
    out.push_str(&format!("- **Goal**: {}\n", graph.run.goal));
    out.push_str(&format!("- **Mode**: `{}`\n", graph.run.mode.as_str()));
    out.push_str(&format!(
        "- **Model Profile**: `{}`\n",
        graph.run.model_profile
    ));
    out.push_str(&format!("- **Status**: `{}`\n", graph.run.status.as_str()));
    out.push_str(&format!("- **Created At**: `{}`\n\n", graph.run.created_at));

    let confirmed: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.verdict_status == Some(VerdictStatus::Confirmed))
        .collect();
    let needs_verify: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.verdict_status == Some(VerdictStatus::NeedsVerify))
        .collect();
    let rejected: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.verdict_status == Some(VerdictStatus::Rejected))
        .collect();

    out.push_str("## Confirmed Findings\n\n");
    if confirmed.is_empty() {
        out.push_str("No confirmed findings recorded in this run.\n\n");
    } else {
        out.push_str("| Node ID | Title | Confidence | Evidence Path | Summary |\n");
        out.push_str("| :--- | :--- | :--- | :--- | :--- |\n");
        for node in &confirmed {
            let conf = node
                .confidence
                .map(|c| format!("{c:.2}"))
                .unwrap_or_else(|| "-".to_string());
            let ev = node.evidence_path.as_deref().unwrap_or("-");
            out.push_str(&format!(
                "| `{}` | {} | {} | `{}` | {} |\n",
                node.id,
                escape_md_cell(&node.title),
                conf,
                ev,
                escape_md_cell(&node.summary)
            ));
        }
        out.push('\n');
    }

    out.push_str("## Verification Funnel Summary\n\n");
    out.push_str(&format!("- **Confirmed**: {}\n", confirmed.len()));
    out.push_str(&format!("- **Needs Verify**: {}\n", needs_verify.len()));
    out.push_str(&format!("- **Rejected**: {}\n", rejected.len()));
    out.push_str(&format!("- **Total Graph Nodes**: {}\n", graph.nodes.len()));
    out.push_str(&format!(
        "- **Total Graph Edges**: {}\n\n",
        graph.edges.len()
    ));

    out.push_str("## Research Flow Graph (Mermaid)\n\n");
    out.push_str("```mermaid\n");
    out.push_str(&export_mermaid(graph));
    out.push_str("```\n");

    out
}

/// Writes `flow.mmd`, `flow.json`, and `writeup.md` into `reports_dir`.
pub fn write_all_reports(graph: &ResearchGraph, reports_dir: &Path) -> anyhow::Result<ReportArtifacts> {
    let (mermaid_path, json_path) = write_exports(graph, reports_dir)?;
    let writeup_path = reports_dir.join("writeup.md");
    let md = generate_writeup_markdown(graph);
    fs::write(&writeup_path, md)?;
    Ok(ReportArtifacts {
        mermaid_path,
        json_path,
        writeup_path,
    })
}

fn escape_md_cell(raw: &str) -> String {
    raw.replace('|', "\\|").replace(['\r', '\n'], " ")
}
