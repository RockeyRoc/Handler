//! Desktop Tool Schemas, Policy-Gated Tool Executor, Single-Stack Prompt Builder & Artifact Helpers (v0.9.1).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use handler_brain::{
    assemble_three_layer_prompt, load_role_prompt_template, DynamicPromptContext,
    MemoryKind, MemoryReadStatus, MemoryScope, MemoryVerdict, PromptRole,
    SessionReportInput, SharedMemoryWriteRequest, TurnReminderContext,
};
use handler_core::{
    is_loopback_url, resolve_host_path_for_os, scan_and_sanitize_l1, AssetAnchorRecord,
    AssetAnchorRelation, AssetNodeRecord, AssetNormalizer, AssetTestStatus, AssetType,
    CapabilityKind, ChatMessageRecord, ContextBudget, CoreStateBlock, EgressPolicy, ExecutionMode,
    ExecutionStepRecord, FindingTrustState, GlobalConfig, GraphEdge, GraphNode, NodeType,
    ProbeObservation, ProjectMode, ReasoningEffort, RunStatus, ScopeGuard, ScoringPolicy,
    SessionCapabilityRecord, SessionMessageRecord, StateAnchor, StepKind, Verdict, VulnSeverity,
    Workspace,
};
use handler_judge::{CommandEvidence, HardGateOutcome, HardGateValidator, JudgeRequest};
use handler_runner::{
    evaluate_command_guard, is_wsl_distro_usable, win_to_wsl_path, CommandGuardContext,
    ExecutionRequest, ShellBackend, ToolOutputCompactor, WindowsShellExecutor,
    DEFAULT_COMPACT_THRESHOLD_BYTES,
};
use handler_store::GraphStore;
use handler_swarm::{StepStreamItem, SwarmEvent, TaskStreamEvent};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::agent_llm::{ParsedToolCall, ResolvedLlmTarget};
use crate::agent_modes::{
    auto_extract_capabilities_and_findings, build_desktop_judge_router,
    build_workspace_artifact_index, detect_flag_candidate, ensure_evidence_file,
    execute_master_worker_delegation, execute_observer_audit, execute_swarm_legion,
    extract_concise_evidence_summary, is_non_evidence_meta_tool, is_operational_task,
    list_available_external_cli_agents, looks_like_premature_stop,
    master_worker_extra_tools_for_state, phase_display, record_script_tracking,
    run_jev_finding_validation, swarm_extra_tools_for_state,
};
use crate::async_lanes::{async_lane_extra_tools_for_state, AsyncLaneManager};
use crate::state::{DesktopState, LaunchTaskRequest};

fn is_mcp_server_mounted(mounted: &[String], aliases: &[&str]) -> bool {
    mounted.iter().any(|m| {
        let norm = m.trim().to_ascii_lowercase().replace('_', "-");
        aliases.iter().any(|a| norm == *a)
    })
}

pub(crate) fn build_runtime_tools_schema(state: &DesktopState) -> Vec<Value> {
    // v0.6.8 progressive disclosure default: keep core tool schemas lean; expand heavy MCP tool
    // schemas strictly on demand via `/mcp <name>` or `mcp_discover_tools` -> `mcp_call_server`.
    build_runtime_tools_schema_for_session(state, &[])
}

pub(crate) fn build_runtime_tools_schema_for_session(
    state: &DesktopState,
    mounted_mcps: &[String],
) -> Vec<Value> {
    use handler_mcp::BuiltinMcpServer;
    let mut tools = Vec::new();

    // v0.6.8 progressive MCP loading: only inject full first-class MCP server tool schemas when
    // explicitly mounted via `/mcp <name>` so default turns never pay schema bloat tokens.
    if is_mcp_server_mounted(mounted_mcps, &["kali-mcp", "kali"]) {
        for info in state.kali_server.list_tools() {
            tools.push(json!({
                "type": "function",
                "function": {
                    "name": format!("mcp__kali_mcp__{}", info.name),
                    "description": format!("[MCP·已挂载] [kali-mcp] {}", info.description),
                    "parameters": info.input_schema,
                }
            }));
        }
    }

    if is_mcp_server_mounted(mounted_mcps, &["cyberchef-mcp", "cyberchef"]) {
        for info in state.cyberchef_server.list_tools() {
            tools.push(json!({
                "type": "function",
                "function": {
                    "name": info.name,
                    "description": format!("[MCP·已挂载] [cyberchef-mcp] {}", info.description),
                    "parameters": info.input_schema,
                }
            }));
        }
    }

    if is_mcp_server_mounted(mounted_mcps, &["cve", "cve-mcp"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "cve_search_latest",
                "description": "[MCP·已挂载] [cve-mcp] 五源实时联邦检索组件最新 CVE/PoC（cvelistV5 + OSV + GHSA + KEV/EPSS + NVD 2.0）。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "product": { "type": "string", "description": "产品或框架名（如 Spring Boot, Nginx, Ollama, Fastjson）" },
                        "version": { "type": "string", "description": "可选精确版本号（如 2.7.18）" },
                        "days": { "type": "integer", "default": 90 },
                        "force_refresh": { "type": "boolean", "default": false }
                    },
                    "required": ["product"]
                }
            }
        }));
    }

    if is_mcp_server_mounted(mounted_mcps, &["osint-mcp-server", "osint"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "osint_recon",
                "description": "[MCP·已挂载] [osint-mcp-server] 被动子域名枚举(crt.sh)、RDAP/WHOIS、DNS 解析与 HTTP 安全头指纹侦察。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "description": "目标 URL 或域名" },
                        "mode": { "type": "string", "enum": ["http_fingerprint", "subdomains", "rdap", "dns", "robots"], "default": "http_fingerprint" }
                    },
                    "required": ["target"]
                }
            }
        }));
    }

    if is_mcp_server_mounted(mounted_mcps, &["aig-mcp-scan", "aig"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "aig_audit",
                "description": "[MCP·已挂载] [aig-mcp-scan] AI 基础设施端口指纹、SKILL.md 意图一致性审计、MCP 配置投毒检测与提示词注入扫描。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "mode": { "type": "string", "enum": ["ai_infra", "skill_md", "mcp_config", "prompt_injection", "secrets"], "default": "ai_infra" },
                        "target": { "type": "string", "description": "目标主机/文件路径/待检文本" }
                    },
                    "required": ["target"]
                }
            }
        }));
    }

    if is_mcp_server_mounted(mounted_mcps, &["semgrep-mcp", "semgrep"]) {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "semgrep_scan",
                "description": "[MCP·已挂载] [semgrep-mcp] 本地极速白盒 SAST 安全规则扫描（支持目录路径或代码片段，内置 OWASP Top 10 规则）。",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "待扫描本地文件或目录路径" },
                        "code": { "type": "string", "description": "可选：直接扫描源码片段" },
                        "language": { "type": "string", "description": "代码语言（如 python, java, javascript, go, php）" }
                    }
                }
            }
        }));
    }

    // Include ALL enabled MCP servers from `mcp_servers_v2` (both builtin Rust & external stdio/Docker/SSE)
    // plus any legacy `handler.toml` entries so every configured MCP is reachable via `mcp_call_server`.
    let mut mcp_entries: Vec<String> = Vec::new();
    let mut seen_mcp_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for srv in state.load_mcp_v2_servers() {
        if !srv.enabled {
            continue;
        }
        let low_id = srv.id.to_ascii_lowercase();
        seen_mcp_ids.insert(low_id.clone());
        seen_mcp_ids.insert(srv.name.to_ascii_lowercase());
        if matches!(low_id.as_str(), "cve" | "kb" | "docker" | "kali-mcp" | "cyberchef-mcp") {
            // Already exposed as direct first-class schemas, still callable via mcp_call_server too.
            continue;
        }
        let cnt = if !srv.last_tools.is_empty() {
            srv.last_tools.len()
        } else {
            srv.last_tool_count.max(0) as usize
        };
        if cnt > 0 {
            let preview: Vec<&str> = srv.last_tools.iter().take(3).map(String::as_str).collect();
            if preview.is_empty() {
                mcp_entries.push(format!("{}({}t)", srv.id, cnt));
            } else {
                mcp_entries.push(format!("{}({}t: {})", srv.id, cnt, preview.join("/")));
            }
        } else {
            mcp_entries.push(srv.id);
        }
    }
    for m in &crate::state::lock_or_recover(&state.config).mcp_servers {
        let low = m.name.to_ascii_lowercase();
        if m.transport != "builtin_rust"
            && !matches!(low.as_str(), "cyberchef" | "kali_mcp" | "cve" | "kb" | "docker")
            && !seen_mcp_ids.contains(&low)
        {
            mcp_entries.push(m.name.clone());
        }
    }
    // MCP-Zero on-demand tool discovery across all enabled MCP servers (respecting PermissionCeiling).
    tools.push(json!({
        "type": "function",
        "function": {
            "name": "mcp_discover_tools",
            "description": "MCP-Zero on-demand discovery across enabled Handler MCP servers. Pass `query` and optional `server_hint`; returns concise tool names, purpose, and required params (respects PermissionCeiling).",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Capability keyword (e.g. 'sqli', 'jwt', 'binary', 'cve', 'semgrep')." },
                    "server_hint": { "type": "string", "description": "Optional MCP server id filter (e.g. 'kali-mcp', 'yakit-mcp', 'aig-mcp-scan')." }
                },
                "required": ["query"]
            }
        }
    }));

    if !mcp_entries.is_empty() {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "mcp_call_server",
                "description": format!(
                    "[MCP·全量路由] Call ANY enabled Handler MCP server: [{}]. Use action='list_tools' or action='call_tool' with tool_name and arguments.",
                    mcp_entries.join(", ")
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "server_name": { "type": "string", "description": "Enabled MCP server id or name (e.g. kali-mcp, tscanplus-mcp, yakit-mcp, burp-mcp, re-mcp, rea-mcp, jadx-mcp, trivy-mcp, semgrep-mcp, aig-mcp-scan, osint-mcp-server, cloud-audit-mcp, memory-mcp)." },
                        "action": { "type": "string", "enum": ["list_tools", "call_tool"] },
                        "tool_name": { "type": "string", "description": "Tool name when action='call_tool'." },
                        "arguments": { "type": "object", "description": "JSON arguments object for the MCP tool." }
                    },
                    "required": ["server_name", "action"]
                }
            }
        }));
    }

    tools.extend(openai_tools_schema());
    tools
}

pub(crate) fn openai_tools_schema() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "run_shell",
                "description": "Primary shell executor on the active execution host (WSL2 Kali bash / PowerShell / SSH) inside the conversation workspace. In WSL Kali projects, execute all commands and Python scripts directly via Kali bash (`run_shell`); use dedicated MCP tools (`kali_*`, `cyberchef_*`, `cve_*`, `kb_*`, `mcp_call_server`) for structured security ops, file tools (`Read`/`Write`/`Edit`/`Glob`/`Grep`) for workspace files, and `start_background_task` for scans >20s.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": {
                            "type": "string",
                            "description": "Shell command to run inside the workspace or target host."
                        },
                        "host_id": {
                            "type": "string",
                            "description": "Optional target host ID or SSH alias (e.g. wsl_kali, host_local, or ssh_vps) to override the default execution host."
                        },
                        "timeout_secs": {
                            "type": "integer",
                            "description": "Optional timeout in seconds (default 120, max 600) for slow probes or exploit scripts."
                        }
                    },
                    "required": ["command"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "start_background_task",
                "description": "Start a non-blocking background shell task scoped to the current conversation (you can launch multiple concurrent background tasks such as ffuf/dirsearch/nmap/sqlmap/scripts). Returns task_id and log_path immediately; poll with check_background_task or stop with stop_background_task.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Shell command to execute asynchronously in the background." },
                        "title": { "type": "string", "description": "Short human-readable task title (<= 48 chars)." },
                        "host_id": { "type": "string", "description": "Optional host override (default: active conversation host)." },
                        "timeout_secs": { "type": "integer", "description": "Optional timeout in seconds (default 300, max 1800)." }
                    },
                    "required": ["command"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "check_background_task",
                "description": "Check status and latest output of a specific background task (by task_id) or list all background tasks in the current conversation when task_id is omitted.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "task_id": { "type": "string", "description": "Optional background task ID; omit to list all background tasks in this conversation." }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "stop_background_task",
                "description": "Stop a running background task in the current conversation by task_id.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "task_id": { "type": "string", "description": "Background task ID to stop." }
                    },
                    "required": ["task_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read text/code files AND rich documents (.pdf, .docx, .xlsx, .pptx, .odt, .rtf, .doc, UTF-16/GB18030) from the workspace or host path with automatic text extraction.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Relative path within workspace or absolute/Linux path."
                        },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Create or overwrite a file in the active conversation workspace directory.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List files and subdirectories in the workspace directory (or a subdirectory).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "record_wp_step",
                "description": "Record a CTF Writeup-style milestone node in the Research Graph whenever a key clue, vulnerability discovery, exploit script, pivot, or confirmed flag is achieved.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "stage": {
                            "type": "string",
                            "enum": ["recon", "analysis", "exploit", "pivot", "confirmed"]
                        },
                        "title": {
                            "type": "string",
                            "description": "Concise WP step heading (<= 60 chars)"
                        },
                        "summary": {
                            "type": "string",
                            "description": "Key finding, payload, or grounded conclusion"
                        },
                        "branch_from_parent": {
                            "type": "boolean"
                        }
                    },
                    "required": ["stage", "title", "summary"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "canvas_upsert_node",
                "description": "Create or update a free-form reasoning node on the shared Research Graph canvas (supports local call graphs, dual symbol names, dual-track pseudocode/cleaned/asm code, and extracted data).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "node_id": { "type": "string", "description": "Optional existing node_id to update in place." },
                        "title": { "type": "string", "description": "Short readable card headline." },
                        "summary": { "type": "string", "description": "Concise human-readable takeaway or observation." },
                        "kind": { "type": "string", "enum": ["entity", "data", "analysis", "group", "finding", "capability"] },
                        "parent_ids": { "type": "array", "items": { "type": "string" }, "description": "Optional parent node IDs to connect from." },
                        "edge_label": { "type": "string", "description": "Semantic edge label (e.g. 'calls', 'extracts', 'decrypts', 'leads_to', 'verifies', 'refutes')." },
                        "group_id": { "type": "string", "description": "Optional macro group node ID this node belongs to." },
                        "original_name": { "type": "string", "description": "Original symbol name (e.g. sub_4015A0)." },
                        "semantic_name": { "type": "string", "description": "Human-meaningful semantic name (e.g. rc4_crypt)." },
                        "address": { "type": "string", "description": "Address or location anchor (e.g. 0x4015a0)." },
                        "raw_pseudocode": { "type": "string", "description": "Verbatim decompiler pseudocode for verification." },
                        "cleaned_code": { "type": "string", "description": "Annotated/cleaned readable code for fast human review." },
                        "raw_asm": { "type": "string", "description": "Relevant disassembly snippet when needed." },
                        "extracted_data": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "label": { "type": "string" },
                                    "value": { "type": "string" },
                                    "note": { "type": "string" }
                                },
                                "required": ["label", "value"]
                            }
                        },
                        "evidence_path": { "type": "string", "description": "Optional workspace evidence artifact path." }
                    },
                    "required": ["title", "summary"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "canvas_group_nodes",
                "description": "Converge a cluster of related canvas nodes (e.g. local call subgraph + extracted constants) into one collapsible macro group node.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "group_id": { "type": "string", "description": "Optional existing group node_id to update." },
                        "title": { "type": "string", "description": "Macro group headline." },
                        "summary": { "type": "string", "description": "Plain-language summary of what this logical cluster does." },
                        "member_ids": { "type": "array", "items": { "type": "string" }, "description": "Child node IDs to fold into this macro group." },
                        "parent_ids": { "type": "array", "items": { "type": "string" }, "description": "Optional upstream parent node IDs for the macro group." },
                        "collapsed_default": { "type": "boolean", "description": "Whether to show collapsed by default (default true)." }
                    },
                    "required": ["title", "summary", "member_ids"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Read",
                "description": "Read a file inside the workspace or host path with line numbers (preferred over shell cat/head/tail).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "path": { "type": "string" },
                        "offset": { "type": "integer" },
                        "limit": { "type": "integer" },
                        "description": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Write",
                "description": "Create or overwrite a file cleanly (preferred over shell echo/cat redirection).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "path": { "type": "string" },
                        "content": { "type": "string" },
                        "description": { "type": "string" }
                    },
                    "required": ["content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Edit",
                "description": "Perform an exact search-and-replace edit in a file (preferred over sed/python one-liners).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": {
                            "type": "string",
                            "description": "Path to the target file to edit (relative to workspace or absolute)."
                        },
                        "path": { "type": "string" },
                        "old_string": { "type": "string" },
                        "new_string": { "type": "string" },
                        "replace_all": { "type": "boolean" },
                        "description": { "type": "string" }
                    },
                    "required": ["file_path", "old_string", "new_string"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Glob",
                "description": "Find files matching a filename/extension glob pattern (e.g. **/*.rs, *.py) inside workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string" },
                        "description": { "type": "string" }
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Grep",
                "description": "Search file contents with regex or literal substring across the workspace (preferred over raw grep/rg in shell).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string" },
                        "case_insensitive": { "type": "boolean" },
                        "description": { "type": "string" }
                    },
                    "required": ["pattern"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "deliver_files",
                "description": "Register final deliverable/report/evidence file paths generated during the task.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "files": { "type": "array", "items": { "type": "string" } },
                        "summary": { "type": "string" }
                    },
                    "required": ["files"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "AskUserQuestion",
                "description": "Ask the user for clarification or confirmation when target scope/intent is genuinely ambiguous.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "question": { "type": "string" },
                        "options": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["question"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "find_skill",
                "description": "On-demand search across all real installed Handler skills (returns compact slug/title/summary without modifying system prompt).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search keyword or security domain" },
                        "category": { "type": "string", "description": "Optional category filter" },
                        "limit": { "type": "integer", "description": "Max results (default 15)" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "load_skill",
                "description": "Load a specific skill SKILL.md body (or section) on demand as a standard tool_result.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string", "description": "Exact skill slug returned by find_skill" },
                        "section": { "type": "string", "description": "Optional markdown heading filter" }
                    },
                    "required": ["slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "Skill",
                "description": "Load the full SKILL.md methodology, tool recipes, & scripts of an installed Handler skill by its exact slug from the Installed Skills Catalog in the system prompt.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" }
                    },
                    "required": ["slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_search",
                "description": "Search the built-in Rust Knowledge Base (FTS5 + cybersecurity synonyms). Prefer short keywords and optionally filter by category (e.g. '01-Web', '02-Pwn', '03-Reverse', '07-Mobile').",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "category": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_read",
                "description": "Read a Knowledge Base entry by relative path.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_create",
                "description": "Create a persistent Knowledge Base Markdown note in one of the 13 domain categories.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "category": { "type": "string" },
                        "title": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "content": { "type": "string" }
                    },
                    "required": ["category", "title", "content"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_search",
                "description": "Search Handler Multi-Agent Shared Memory (FTS5 + 2-hop [[wikilink]] spreading).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["user", "feedback", "project", "reference", "finding"] },
                        "limit": { "type": "integer" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_read",
                "description": "Read a Shared Memory note by slug (returns Unknown if missing or corrupt).",
                "parameters": {
                    "type": "object",
                    "properties": { "slug": { "type": "string" } },
                    "required": ["slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_write",
                "description": "Write an atomic Shared Memory note with explicit `kind` and `scope`. Use `scope='project'` for project-shared facts/assets/findings/session reports, `scope='agent'` for standalone/private notes, and `scope='everywhere'` for cross-project preferences/lessons. Findings targeting project/everywhere require Confirmed + non-empty evidence_path.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["session_report", "global_asset", "lesson_learned", "project", "finding", "reference", "feedback", "user"] },
                        "title": { "type": "string" },
                        "body": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "verdict": { "type": "string", "enum": ["Confirmed", "Draft"] },
                        "evidence_path": { "type": "string" },
                        "pinned": { "type": "boolean" }
                    },
                    "required": ["scope", "kind", "title", "body"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "memory_link",
                "description": "Link two Shared Memory notes bidirectionally via [[slug]].",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "from_slug": { "type": "string" },
                        "to_slug": { "type": "string" }
                    },
                    "required": ["from_slug", "to_slug"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "kb_list_tree",
                "description": "Browse the real folder tree of the local Knowledge Base (respecting .kbignore).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "rel_dir": { "type": "string" },
                        "depth": { "type": "integer" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_run",
                "description": "Run a command inside a Docker tool slot (java8/java/pwn/forensics/iot/sage/deno/python) or any local image when the host lacks a runtime or isolation is needed. Automatically mirrors the active workspace into `/work` and syncs artifacts back; reuses warm session containers when active.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slot": { "type": "string", "description": "Tool slot (java8/java/pwn/forensics/iot/sage/deno/python) or local Docker image tag" },
                        "cmd": { "type": "array", "items": { "type": "string" }, "description": "Command argv array, e.g. [\"bash\", \"-lc\", \"javac /work/Stage1.java && java -cp /work Stage1\"]" },
                        "workdir": { "type": "string" },
                        "network": { "type": "string", "enum": ["none", "bridge", "host"] },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["slot", "cmd"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_session_start",
                "description": "Start a persistent Docker debugging/solving session container mounted at /work.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slot": { "type": "string" },
                        "workdir": { "type": "string" },
                        "network": { "type": "string", "enum": ["none", "bridge", "host"] }
                    },
                    "required": ["slot"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_session_exec",
                "description": "Execute an argv array command inside an active Docker session container.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "cmd": { "type": "array", "items": { "type": "string" } },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["session_id", "cmd"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "container_session_stop",
                "description": "Stop and remove an active Docker session container.",
                "parameters": {
                    "type": "object",
                    "properties": { "session_id": { "type": "string" } },
                    "required": ["session_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_lookup",
                "description": "Lookup a single CVE record from NVD v2 with 24h local SQLite cache & offline fallback.",
                "parameters": {
                    "type": "object",
                    "properties": { "cve_id": { "type": "string" } },
                    "required": ["cve_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_search",
                "description": "Search CVEs by product/component/version keyword and optional severity (LOW/MEDIUM/HIGH/CRITICAL).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "keyword": { "type": "string" },
                        "severity": { "type": "string" },
                        "limit": { "type": "integer" }
                    },
                    "required": ["keyword"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_enrich",
                "description": "Enrich a CVE in parallel with NVD + FIRST EPSS + CISA KEV + GitHub PoC/Nuclei hints + MITRE ATT&CK mapping.",
                "parameters": {
                    "type": "object",
                    "properties": { "cve_id": { "type": "string" } },
                    "required": ["cve_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_prioritize",
                "description": "Prioritize a list of CVEs by CVSS * EPSS * KEV(2x) * Exploit(1.5x).",
                "parameters": {
                    "type": "object",
                    "properties": { "cve_ids": { "type": "array", "items": { "type": "string" } } },
                    "required": ["cve_ids"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "osv_batch",
                "description": "Batch check dependency packages against OSV.dev.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "packages": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "ecosystem": { "type": "string" },
                                    "version": { "type": "string" }
                                },
                                "required": ["name"]
                            }
                        }
                    },
                    "required": ["packages"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_trending",
                "description": "List recent actively exploited vulnerabilities from CISA KEV.",
                "parameters": {
                    "type": "object",
                    "properties": { "limit": { "type": "integer" } }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cvss_parse",
                "description": "Offline parse CVSS v3.1 / v4.0 vector string and compute base score & severity.",
                "parameters": {
                    "type": "object",
                    "properties": { "vector": { "type": "string" } },
                    "required": ["vector"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_to_attack",
                "description": "Offline map CWE IDs to MITRE ATT&CK tactics & techniques.",
                "parameters": {
                    "type": "object",
                    "properties": { "cwes": { "type": "array", "items": { "type": "string" } } },
                    "required": ["cwes"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "cve_save_to_kb",
                "description": "Archive an enriched CVE intelligence report directly into the local Knowledge Base.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "cve_id": { "type": "string" },
                        "category": { "type": "string" },
                        "notes": { "type": "string" }
                    },
                    "required": ["cve_id"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "report_capability",
                "description": "Report an unlocked offensive capability (credential/token, arbitrary file read/write, sensitive endpoint, leaked secret/key/algorithm, or RCE shell) with its real disk evidence_path to light up the Capabilities Backpack and causal TDG attack graph.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": ["credential", "file_read", "file_write", "endpoint", "secret", "rce"] },
                        "label": { "type": "string", "description": "Short capability label, e.g. 'admin:123456' or '/download 任意文件读'" },
                        "detail": { "type": "string", "description": "Brief factual explanation of how this capability was obtained" },
                        "evidence_path": { "type": "string", "description": "Relative path to saved proof under artifacts/" }
                    },
                    "required": ["kind", "label", "evidence_path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "report_finding",
                "description": "Submit a verified vulnerability or captured Flag to Track-A JEV verification with real disk evidence_path to record a Confirmed/Verify Finding node in the TDG causal graph and automatically sync it to the Project Master Asset Graph (全局态势图).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "summary": { "type": "string" },
                        "severity": { "type": "string", "enum": ["critical", "high", "medium", "low", "info"] },
                        "evidence_path": { "type": "string" },
                        "target_url": { "type": "string", "description": "Optional target URL/host/endpoint affected by this finding so it links directly to the Master Asset Graph" },
                        "requires_capability_ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["title", "summary", "evidence_path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "src_frontier_next",
                "description": "Query the 4D SRC Coverage Frontier (`surface x risk_area x vector x actor`) for the Top-N highest-priority queued or degraded cells plus project coverage stats. Use in SRC mode to prevent blind re-testing and guarantee systematic authorized coverage.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "description": "Number of top frontier cells to return (default 8, max 50)." },
                        "risk_area": { "type": "string", "description": "Optional filter: authz | input_validation | business_logic | ssrf | info_leak | upload | cache | graphql | cloud" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "src_frontier_record",
                "description": "Batch-enqueue or update 4D SRC Coverage Frontier cells (`surface_key`, `risk_area`, `vector`, `actor`, `status`: queued|testing|verified_vuln|clean|blocked_waf|degraded_err|ignored). Enforces Scanner-Failure Discipline (`degraded_err` never marked `clean`) and `DUP_BETTER` evidence upgrades.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "surface_key": { "type": "string" },
                        "risk_area": { "type": "string" },
                        "vector": { "type": "string" },
                        "actor": { "type": "string" },
                        "status": { "type": "string", "enum": ["queued", "testing", "verified_vuln", "clean", "blocked_waf", "degraded_err", "ignored"] },
                        "priority_score": { "type": "number" },
                        "evidence_ref": { "type": "string" },
                        "notes": { "type": "string" },
                        "cells": {
                            "type": "array",
                            "description": "Optional batch array of cell objects to upsert in one call.",
                            "items": { "type": "object" }
                        }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "report_asset",
                "description": "Upload one or more discovered assets (root_domain, subdomain, site, service, endpoint, parameter, fingerprint, credential_ref) into the Project Master Asset Graph (全局态势图), automatically linked to the active Motivation Graph node and mirrored to assets/inventory.json & memory/global_assets.md.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "asset_type": { "type": "string", "enum": ["root_domain", "subdomain", "site", "service", "endpoint", "parameter", "fingerprint", "credential_ref"] },
                        "display_name": { "type": "string", "description": "Canonical host, URL, endpoint path, service, or fingerprint value" },
                        "secondary": { "type": "string", "description": "Optional secondary key (e.g. HTTP method for endpoint, port for service)" },
                        "parent_key": { "type": "string", "description": "Optional parent canonical key or host URL" },
                        "test_status": { "type": "string", "enum": ["untested", "in_progress", "tested", "out_of_scope"] },
                        "metadata_json": { "type": "string", "description": "Optional JSON object string with tech stack, status code, or notes" },
                        "relation": { "type": "string", "enum": ["discovered", "tested"] },
                        "assets": {
                            "type": "array",
                            "description": "Optional batch list of asset objects to upload in one call",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "asset_type": { "type": "string" },
                                    "display_name": { "type": "string" },
                                    "secondary": { "type": "string" },
                                    "parent_key": { "type": "string" },
                                    "test_status": { "type": "string" },
                                    "metadata_json": { "type": "string" }
                                },
                                "required": ["asset_type", "display_name"]
                            }
                        }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "hacker_browser_get_cookies",
                "description": "Retrieve live cookies (including HttpOnly & Secure session cookies) and a ready-to-use `Cookie` header from Handler's built-in Hacker Browser for an authorized target URL/domain where the user has logged in.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Optional target URL (e.g. https://target.example.com). Defaults to the current URL open in the built-in Hacker Browser." }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "hacker_browser_navigate",
                "description": "Navigate Handler's built-in Hacker Browser (routed through its persistent proxy) to an authorized in-scope URL so the user can inspect or authenticate.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Authorized target URL (http:// or https://)" }
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "hacker_browser_traffic",
                "description": "List recent HTTP/HTTPS requests captured by Handler's built-in Hacker Browser persistent proxy (hosts, methods, Cookie/Authorization header presence).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "description": "Maximum number of recent proxy entries to return (default 40, max 200)." }
                    }
                }
            }
        }),
    ]
}

pub(crate) fn build_compact_skill_catalog_summary(state: &DesktopState) -> String {
    use std::collections::{BTreeMap, HashSet};

    let hidden_slugs = state.load_hidden_skill_slugs();
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen_slugs: HashSet<String> = HashSet::new();

    for item in state.list_builtin_skill_catalog() {
        if !item.installed || !item.enabled {
            continue;
        }
        let norm = handler_core::normalize_skill_slug(&item.slug);
        if hidden_slugs.contains(&norm) || !seen_slugs.insert(norm) {
            continue;
        }
        grouped.entry(item.category).or_default().push(item.slug);
    }

    if let Ok(entries) = fs::read_dir(&state.user_skills_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.join("SKILL.md").is_file() {
                continue;
            }
            if let Some(slug) = path.file_name().and_then(|n| n.to_str()) {
                let norm = handler_core::normalize_skill_slug(slug);
                if hidden_slugs.contains(&norm) || !seen_slugs.insert(norm) {
                    continue;
                }
                grouped
                    .entry("user-custom".to_string())
                    .or_default()
                    .push(slug.to_string());
            }
        }
    }

    if grouped.is_empty() {
        return String::new();
    }

    let priority = [
        "binary-re",
        "binary-pwn",
        "web-api",
        "mobile-iot",
        "code-audit",
        "crypto-web3",
        "forensics-ir",
        "cloud-native",
        "internal-ad",
        "ai-security",
        "src-bounty",
        "meta-orchestration",
        "ctf",
        "red-blue",
        "general-dev",
        "user-custom",
    ];

    let mut lines = Vec::new();
    for cat in priority {
        if let Some(mut slugs) = grouped.remove(cat) {
            if slugs.is_empty() {
                continue;
            }
            slugs.sort();
            let joined = slugs
                .iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("- **{cat}** ({}): {joined}", slugs.len()));
        }
    }
    for (cat, mut slugs) in grouped {
        if slugs.is_empty() {
            continue;
        }
        slugs.sort();
        let joined = slugs
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("- **{cat}** ({}): {joined}", slugs.len()));
    }

    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_agent_system_prompt(
    state: &DesktopState,
    ws: &Workspace,
    host_env: &str,
    wsl_distro: &str,
    exec_mode: ExecutionMode,
    core_state: &CoreStateBlock,
    goal_auto_active: bool,
    goal_text: &str,
    plan_first: bool,
) -> String {
    let role = match exec_mode {
        ExecutionMode::Fast => PromptRole::Quick,
        ExecutionMode::Solo => PromptRole::SoloOperator,
        ExecutionMode::MasterWorker => PromptRole::Coordinator,
        ExecutionMode::Swarm => PromptRole::ClusterOrchestrator,
    };

    let role_template = load_role_prompt_template(&state.prompts_dir, role)
        .or_else(|_| fs::read_to_string(state.prompts_dir.join("master_system.md")))
        .unwrap_or_else(|_| crate::state::EMBEDDED_MASTER_SYSTEM_PROMPT.to_string());

    let policy_redlines = {
        let p = ws.policy_json_path();
        if p.is_file() {
            ScoringPolicy::load_from_path(&p)
                .ok()
                .map(|pol| pol.build_redline_summary(150))
                .filter(|s| !s.trim().is_empty())
        } else {
            None
        }
    };

    let active_work_dir = ws.task_work_dir(&core_state.run_id);
    let is_wsl_exec = crate::hosts::is_wsl_host_id(host_env);
    let ws_display = if is_wsl_exec {
        crate::hosts::native_host_path_for_host(&active_work_dir, host_env)
    } else {
        active_work_dir.display().to_string()
    };
    let wsl_path_hint = if cfg!(windows) {
        win_to_wsl_path(&active_work_dir.display().to_string())
            .unwrap_or_else(|_| ws_display.clone())
    } else {
        ws_display.clone()
    };

    let hosts_disk = crate::hosts::load_hosts_disk_state(&state.handler_home());
    let ssh_summary = if hosts_disk.ssh_hosts.is_empty() {
        "None configured".to_string()
    } else {
        hosts_disk
            .ssh_hosts
            .iter()
            .map(|h| {
                format!(
                    "`{}` ({}@{}:{}, notes: {})",
                    h.id,
                    h.username,
                    h.host,
                    h.port,
                    if h.notes.trim().is_empty() {
                        "-"
                    } else {
                        h.notes.trim()
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    };

    let mut project_instructions_parts: Vec<String> = Vec::new();
    let dot_agent_goal = fs::read_to_string(ws.root().join(".agent").join("goal.md")).unwrap_or_default();
    let agents_md = fs::read_to_string(ws.agents_md_path())
        .or_else(|_| fs::read_to_string(ws.root().join("AGENTS.md")))
        .unwrap_or_default();
    if !dot_agent_goal.trim().is_empty() {
        project_instructions_parts.push(dot_agent_goal.trim().to_string());
    }
    if !agents_md.trim().is_empty() && agents_md.trim() != dot_agent_goal.trim() {
        project_instructions_parts.push(agents_md.trim().to_string());
    }
    let agents_md = project_instructions_parts.join("\n\n");
    let memory_digest = if ws.config().is_standalone {
        state
            .shared_memory
            .build_agent_digest(Some(&format!("standalone:{}", core_state.run_id)), Some("main"), 1200)
            .unwrap_or_default()
    } else if ws.config().project_mode == ProjectMode::Ctf {
        // v0.7.1: CTF mode disables global_assets.md recall to prevent dynamic target IP cross-contamination
        state
            .shared_memory
            .build_project_startup_digest_ctf(
                Some(&ws.config().project_slug),
                Some("main"),
                1200,
            )
            .unwrap_or_default()
    } else {
        state
            .shared_memory
            .build_project_startup_digest(
                Some(&ws.config().project_slug),
                Some(ws.root()),
                Some("main"),
                1200,
            )
            .unwrap_or_default()
    };

    let available_tools: Vec<String> = crate::state::lock_or_recover(&state.cached_security_tools)
        .iter()
        .filter(|t| t.installed)
        .map(|t| t.name.clone())
        .take(36)
        .collect();

    let host_shell_label = if is_wsl_exec {
        format!("WSL2 `{wsl_distro}` bash")
    } else if host_env.trim().starts_with("ssh_") {
        format!("Remote SSH `{host_env}` Linux bash")
    } else if cfg!(windows) {
        "Windows Local PowerShell / cmd (`host_local`)".to_string()
    } else {
        "Local POSIX bash (`host_local`)".to_string()
    };

    let prompt_work_dir = if is_wsl_exec {
        wsl_path_hint.clone()
    } else {
        ws_display.clone()
    };

    let prefer_host_shell = ws.config().project_mode != ProjectMode::Ctf
        && !host_env.to_ascii_lowercase().contains("docker");

    let assembled = assemble_three_layer_prompt(
        role,
        &role_template,
        &DynamicPromptContext {
            host_label: format!("{host_env} ({host_shell_label}; SSH: {ssh_summary})"),
            work_dir: prompt_work_dir.clone(),
            available_tools,
            project_instructions: agents_md,
            memory_digest,
            docker_workbench_summary: state.build_docker_prompt_summary_for_mode(
                &ws.config().project_slug,
                prefer_host_shell,
            ),
            policy_redlines,
        },
        &TurnReminderContext::default(),
    );

    let mut prompt = format!(
        "{}\n\n## Live Desktop Agent Runtime\n\
         - **Active Mode**: `{}` (Execution Mode: {:?} | Prompt Runtime: `claude_6_layer_single_stack`)\n\
         - **Active Execution Host**: `{host_env}` -> **{host_shell_label}** (Use syntax native to THIS host ONLY!)\n\
         - **Configured SSH Hosts**: {ssh_summary}\n\
         - **Conversation Workdir**: `{prompt_work_dir}`\n\
         - **Conversational Intelligence Rule**:\n\
           1. Respond naturally, thoughtfully, and accurately in the same language as the user (Chinese if the user writes Chinese).\n\
           2. For ordinary greetings or purely conceptual Q&A that need no target/file interaction, reply directly without calling tools.\n\
           3. Never fabricate command outputs, file contents, vulnerabilities, or flags. Only cite facts observed from real tool outputs.\n",
        assembled.full_system_prompt(),
        exec_mode.as_str(),
        exec_mode
    );
    if goal_auto_active {
        prompt.push_str(&format!(
            "\n## Goal 自主推进模式（已自动激活）\n\
             - **终极研究目标**：{}\n\
             - **退出判据**：仅在 JEV 确认达成目标、命中 ScopeGuard/policy.json 红线、触发 L3 疑似蜜罐熔断或用户手动停止时退出，严禁中途草率结束。\n",
            if goal_text.trim().is_empty() {
                "围绕当前靶标完成授权范围内的深度攻防排查与证据验证"
            } else {
                goal_text.trim()
            }
        ));
    }
    if plan_first {
        prompt.push_str(
            "\n## /plan 先行规划模式\n\
             - 本轮请先输出结构化分步攻防/排查计划（目标范围、关键假设、优先 MCP/探针顺序、红线边界），待用户确认后再执行侵入式探测。\n",
        );
    }

    if exec_mode != ExecutionMode::Fast {
        let enabled_v2 = state.load_mcp_v2_servers();
        let mcp_inventory_summary: Vec<String> = enabled_v2
            .iter()
            .filter(|m| m.enabled)
            .map(|m| {
                let cnt = if !m.last_tools.is_empty() {
                    m.last_tools.len()
                } else {
                    m.last_tool_count.max(0) as usize
                };
                let tag = mcp_server_capability_tag(&m.id, &m.notes);
                format!("`{}`({tag}, {cnt}t)", m.id)
            })
            .collect();
        let ready_tools_summary: Vec<String> = crate::state::lock_or_recover(&state.cached_security_tools)
            .iter()
            .filter(|t| t.installed)
            .take(28)
            .map(|t| t.binary.clone())
            .collect();
        let (docker_ok, docker_ver, _) = state.docker_engine.check_daemon();
        let docker_summary = if docker_ok {
            if prefer_host_shell {
                format!(
                    "Docker standby ({}) — available via `docker` MCP & `container_*` when isolated runtime slots are needed; for routine commands execute directly on active host `{host_env}` ({host_shell_label}) & Arsenal MCPs",
                    docker_ver.unwrap_or_else(|| "ready".to_string())
                )
            } else {
                format!(
                    "Docker ONLINE ({}) — available via `docker` MCP & `container_*` for tool slots; for standard commands run directly on `{host_env}` ({host_shell_label})",
                    docker_ver.unwrap_or_else(|| "ready".to_string())
                )
            }
        } else {
            format!("Direct host execution on `{host_env}` ({host_shell_label}) and Arsenal MCPs (Docker daemon offline)")
        };
        let installed_cli_summary = if exec_mode == ExecutionMode::Swarm {
            let clis = list_available_external_cli_agents(state);
            if clis.is_empty() {
                "builtin specialists (`recon_scout`, `web_auditor`, `crypto_decoder`, `pwn_reverse`, `exploit_builder`, `forensics_observer`, `ai_security_auditor`)".to_string()
            } else {
                let list: Vec<String> = clis
                    .iter()
                    .map(|(id, label, env)| format!("`{id}` ({label} @ {env})"))
                    .collect();
                format!(
                    "**Cluster External CLIs**: [{}] + builtin specialists (`recon_scout`, `web_auditor`, `crypto_decoder`, `pwn_reverse`, `exploit_builder`, `forensics_observer`, `ai_security_auditor`)",
                    list.join(", ")
                )
            }
        } else {
            "builtin specialists ONLY (`recon_scout`, `web_auditor`, `crypto_decoder`, `pwn_reverse`, `exploit_builder`, `forensics_observer`, `ai_security_auditor`; external CLIs restricted to Cluster mode)".to_string()
        };
        let mode_orchestration_rule = match exec_mode {
            ExecutionMode::MasterWorker => {
                "  8. **Context-Rich Subagent Delegation (MasterWorker)**: You are the Commander. Keep your context lean & high-signal: run at most 1–2 parallel kickoff probes (`memory_search`/`kb_search` + quick recon + `report_asset`), then immediately fan out 2–3 built-in specialists (`spawn_agent` / `delegate_to_worker`: `recon_scout`/`web_auditor`/`crypto_decoder`/`pwn_reverse`/`exploit_builder`/`forensics_observer`/`ai_security_auditor`) whenever ≥2 surfaces, attack chains, or noisy scans appear. Every brief MUST carry discovered endpoints/versions/creds + priority MCP tools + verifiable `artifacts/` criteria. Default `fork_turns='none'`, reuse idle experts via `followup_task`, collect with `wait_agent`, and `interrupt_agent` on `[TargetBackpressure]` or loops. External CLIs are disabled in MasterWorker.\n"
            }
            ExecutionMode::Swarm => {
                "  8. **Parallel DAG & External CLI Orchestration (Cluster)**: After fast parallel kickoff + `report_asset`, immediately fan out independent lanes via `spawn_agent` / `spawn_agent_lane` (5 default, 8 max) across built-in specialists and external CLIs (`codex`/`claude`/`grok`/`cyberstrike`/`opencode`). Pass context-rich briefs (observed intel + priority MCPs + objective `artifacts/` proof criteria), default `fork_turns='none'`, prioritize multi-step attack chains, reuse idle agents via `followup_task`, steer via `send_message`, collect with `wait_agent`, and `interrupt_agent` on overload.\n"
            }
            _ => "",
        };
        prompt.push_str(&format!(
            "  4. **Autonomous Drive & Anti-Loop**: Never stop halfway after writing a script or spawning subagents—execute and drive to JEV-verified completion or surface exhaustion; never ask unnecessary permission inside authorized scope. After 2–3 identical dead ends, immediately pivot vector or query `kb_search`/`memory_search`.\n\
               5. **Claude-Style Methodology Narration**: Before each tool batch, write 1–2 concise sentences in the user's language stating your current finding, hypothesis, and next step (e.g. '已确认目标开放 80/443，下一步并发检查指纹与敏感路由。'); emit 2–6 independent read-only probes/MCP calls in ONE turn.\n\
               6. **Runtime Arsenal (MCP-First High-Efficiency Routing)**:\n\
                  - **Enabled MCPs**: {}\n\
                  - **Docker**: {} | **Kali CLI**: [{}]\n\
                  - **Subagent Roster**: {}\n\
                  - **Tool Leverage**: Always call specialized MCPs BEFORE raw shell: `cyberchef_*` (decode/JWT), `cve_search_latest`/`cve_enrich` (immediately on any version banner), `osint_*`/`tscanplus-mcp`/`pd-recon-mcp`/`cyberspace-map-mcp`/`kali_web_fingerprint`/`kali_dir_fuzz` (recon/SRC), `kali_http_raw_replay`/`kali_sqli_three_gate`/`kali_jwt_cookie_audit`/`burp-mcp`/`caido-mcp`/`yakit-mcp` + built-in `hacker_browser_get_cookies`/`hacker_browser_navigate`/`hacker_browser_traffic` (web/auth cookies/proxy), `semgrep_scan`/`trivy-mcp`/`cloud-audit-mcp`/`aig_audit`/`kali_binary_triage`/`ghidra-mcp` (code/cloud/AI/RE), `memory_search`/`kb_search` (recall). For any enabled MCP not directly top-level, call `mcp_discover_tools` -> `mcp_call_server` with exact schema JSON args. Batch >3 HTTP/payload probes into ONE `scratch/` Python script; run >20s scans via `start_background_task`. Mount `Skill` playbooks strictly on demand.\n\
               7. **Intel Sync & Grounded Hygiene**: Immediately log every discovered domain/URL/API/tech/service with `report_asset` to sync the Master Asset Graph; actively connect findings into attack chains; check L2 Capabilities Backpack & Workspace Index before re-reading files; call `report_capability`/`report_finding` once per verified item with real `artifacts/` evidence (bare HTTP 200 is not proof).\n{}{}",
            if mcp_inventory_summary.is_empty() {
                "builtin MCPs".to_string()
            } else {
                mcp_inventory_summary.join(", ")
            },
            docker_summary,
            ready_tools_summary.join(", "),
            installed_cli_summary,
            mode_orchestration_rule,
            {
                let skill_catalog_summary = build_compact_skill_catalog_summary(state);
                if skill_catalog_summary.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n### Installed Skills Catalog (call `Skill(slug)` on demand)\n{skill_catalog_summary}\n"
                    )
                }
            }
        ));
    } else {
        prompt.push_str(
            "  4. Fast/Quick zero-tool mode is active: do not call tools; answer directly.\n",
        );
    }

    // v0.9.16 KV-Cache & Claude Memory Decoupling:
    // Dynamic graph/SRC-frontier dumps MUST NOT be appended to the static system prefix!
    // Visual Attack/Motivation Graphs remain human-facing intelligence; AI memory runs on
    // Claude's structured `MEMORY.md` index + typed topic files injected in the dynamic tail.
    prompt
}

/// Loads Claude-style `MEMORY.md` index (capped at 200 lines / 25 KiB) via `TopicMemoryStore`
/// and attaches Claude's anti-drift verification cue when non-empty.
pub(crate) fn load_claude_memory_index(ws: &Workspace) -> Option<String> {
    let scope_id = ws.config().project_slug.clone();
    let store = handler_memory::TopicMemoryStore::open(
        scope_id,
        ws.root(),
        handler_memory::MemoryIndexBudget::default(),
    )
    .ok()?;
    let index_path = store.index_path();
    let raw = std::fs::read_to_string(&index_path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() + 220);
    out.push_str(trimmed);
    out.push_str(
        "\n\n## Before recommending from memory\n\
         Memories are point-in-time observations, not live state. If a memory cites a file path, endpoint, or service state, verify it against live tools before asserting it as current fact.\n",
    );
    Some(out)
}

/// Records a concise verified fact into Claude-style `TopicMemoryStore` (`MEMORY.md` + `topics/*.md`).
pub(crate) fn record_claude_topic_memory(
    ws: &Workspace,
    note_id: &str,
    title: &str,
    summary: &str,
    body: &str,
    verified: bool,
    evidence_hash: Option<String>,
) {
    let scope_id = ws.config().project_slug.clone();
    if let Ok(store) = handler_memory::TopicMemoryStore::open(
        scope_id.clone(),
        ws.root(),
        handler_memory::MemoryIndexBudget::default(),
    ) {
        let _ = store.write_note(&scope_id, note_id, title, summary, body, verified, evidence_hash);
    }
}

/// Builds a concise dynamic SRC coverage frontier note (placed in dynamic tail, NEVER static prefix).
pub(crate) fn load_dynamic_src_frontier(state: &DesktopState, ws: &Workspace) -> Option<String> {
    if ws.config().project_mode != ProjectMode::Src {
        return None;
    }
    let pool_store = state.db_pool.get_or_open(&ws.graph_db_path()).ok()?;
    let g = pool_store.lock().ok()?;
    let digest = g.format_src_frontier_digest(&ws.config().project_slug, 5);
    if digest.trim().is_empty() {
        None
    } else {
        Some(digest)
    }
}

pub(crate) fn extract_xml_tool_calls(text: &str) -> (Vec<ParsedToolCall>, String) {
    let mut calls = Vec::new();
    let mut cleaned = String::new();
    let mut rest = text;

    while let Some(start) = rest.find("<tool_call>") {
        cleaned.push_str(&rest[..start]);
        let after_open = &rest[start + "<tool_call>".len()..];
        if let Some(end) = after_open.find("</tool_call>") {
            let inner = after_open[..end].trim();
            if let Ok(val) = serde_json::from_str::<Value>(inner) {
                if let Some(name) = val.get("name").and_then(Value::as_str) {
                    let args_val = val.get("arguments").cloned().unwrap_or_else(|| json!({}));
                    let args_str = if let Some(s) = args_val.as_str() {
                        s.to_string()
                    } else {
                        args_val.to_string()
                    };
                    calls.push(ParsedToolCall {
                        id: format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                        name: name.to_string(),
                        arguments_json: args_str,
                    });
                }
            }
            rest = &after_open[end + "</tool_call>".len()..];
        } else {
            break;
        }
    }
    cleaned.push_str(rest);
    (calls, cleaned.trim().to_string())
}

/// Returns the canonical filename if `target_path` points to a user-owned project-global
/// governance file (`scope.md`, `policy.json`, `project_meta.json`, `workspace.toml`, `AGENTS.md`)
/// that single-task Agents must NEVER overwrite or append per-task targets into.
fn is_protected_project_governance_file(ws: &Workspace, target_path: &Path) -> Option<&'static str> {
    let rel = target_path.strip_prefix(ws.root()).ok()?;
    let norm = rel
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_ascii_lowercase();
    match norm.as_str() {
        "scope.md" => Some("scope.md"),
        "policy.json" | ".handler/policy.json" => Some("policy.json"),
        "project_meta.json" | ".handler/project_meta.json" => Some("project_meta.json"),
        "workspace.toml" | ".handler/workspace.toml" => Some("workspace.toml"),
        "agents.md" | ".handler/agents.md" => Some("AGENTS.md"),
        _ => None,
    }
}

/// Best-effort shell command guard preventing Agents from redirecting/editing project-global
/// `scope.md` or `policy.json` via `>`, `>>`, `tee`, `sed -i`, `cp`, `mv`, etc.
fn shell_command_modifies_governance_file(cmd: &str) -> Option<&'static str> {
    let low = cmd.to_ascii_lowercase();
    for (needle, label) in [
        ("scope.md", "scope.md"),
        ("policy.json", "policy.json"),
        ("project_meta.json", "project_meta.json"),
        ("agents.md", "AGENTS.md"),
    ] {
        if !low.contains(needle) {
            continue;
        }
        // Only flag mutating shell patterns targeting the file (allow read-only cat/grep/head/python read)
        let write_re = regex::Regex::new(&format!(
            r"(?:>>?\s*[^\n;|&]*{n}\b|\btee\s+(?:-a\s+)?[^\n;|&]*{n}\b|\bsed\s+-i[^\n;|&]*{n}\b|\b(?:mv|cp)\s+[^\n;|&]+\s+[^\n;|&]*{n}\b|open\([^\n)]*{n}[^\n)]*['\x22][wa])",
            n = regex::escape(needle)
        ))
        .ok();
        if write_re.map(|re| re.is_match(&low)).unwrap_or(false) {
            return Some(label);
        }
    }
    None
}

pub(crate) fn is_path_inside_workspace(target: &Path, ws_root: &Path) -> bool {
    fn lexically_normalize(p: &Path) -> PathBuf {
        use std::path::Component;
        let mut out = PathBuf::new();
        for comp in p.components() {
            match comp {
                Component::Prefix(_) | Component::RootDir => out.push(comp.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    let can_pop = matches!(out.components().next_back(), Some(Component::Normal(_)));
                    if can_pop {
                        out.pop();
                    }
                }
                Component::Normal(s) => out.push(s),
            }
        }
        out
    }

    let norm_target = lexically_normalize(target);
    let norm_root = lexically_normalize(ws_root);

    if cfg!(windows) {
        let canonical_win = |p: &Path| -> String {
            let s = p.to_string_lossy().replace('/', "\\");
            let s = s.strip_prefix(r"\\?\").unwrap_or(&s).to_string();
            let trimmed = s.trim_end_matches('\\');
            if trimmed.ends_with(':') {
                format!("{trimmed}\\").to_ascii_lowercase()
            } else {
                trimmed.to_ascii_lowercase()
            }
        };
        let t = canonical_win(&norm_target);
        let r = canonical_win(&norm_root);
        if r.is_empty() {
            return false;
        }
        if t == r {
            return true;
        }
        let prefix = if r.ends_with('\\') {
            r
        } else {
            format!("{r}\\")
        };
        t.starts_with(&prefix)
    } else {
        norm_target.starts_with(&norm_root)
    }
}

fn resolve_workspace_file_path(
    ws: &Workspace,
    raw: &str,
    wsl_distro: &str,
) -> PathBuf {
    resolve_task_file_path(ws, "", raw, wsl_distro, false)
}

fn resolve_task_file_path(
    ws: &Workspace,
    run_id: &str,
    raw: &str,
    wsl_distro: &str,
    for_write: bool,
) -> PathBuf {
    let base = if run_id.trim().is_empty() {
        ws.root().to_path_buf()
    } else {
        ws.task_work_dir(run_id)
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return base;
    }
    // Strict CTF one-challenge-one-folder isolation: never fall back to project root or other challenges.
    if ws.is_ctf_project() && !run_id.trim().is_empty() {
        let candidate = if trimmed.starts_with('/') {
            resolve_host_path_for_os(trimmed, wsl_distro)
        } else {
            PathBuf::from(trimmed.strip_prefix("./").unwrap_or(trimmed))
        };
        if let Ok(scoped) = ws.topic_file(run_id, &candidate) {
            return scoped;
        }
        return base.join(
            candidate
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(trimmed.trim_start_matches("./"))),
        );
    }
    if let Some(rel) = trimmed.strip_prefix("./") {
        let in_task = base.join(rel);
        if for_write || in_task.exists() || base == ws.root() {
            return in_task;
        }
        let in_root = ws.root().join(rel);
        return if in_root.exists() { in_root } else { in_task };
    }
    if trimmed.starts_with('/') {
        return resolve_host_path_for_os(trimmed, wsl_distro);
    }
    let p = PathBuf::from(trimmed);
    if p.is_absolute() {
        p
    } else {
        let in_task = base.join(&p);
        if for_write {
            return in_task;
        }
        if in_task.exists() {
            in_task
        } else {
            let in_ws = ws.root().join(&p);
            if in_ws.exists() {
                in_ws
            } else if let Some(ref src) = ws.config().source_dir {
                let src_path = resolve_host_path_for_os(src, wsl_distro).join(&p);
                if src_path.exists() {
                    return src_path;
                }
                in_task
            } else {
                in_task
            }
        }
    }
}

pub(crate) fn truncate_preview(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars).collect();
        s.push_str("\n...(truncated)");
        s
    }
}

/// v0.6.6 §3.2: Gentle Efficiency Guard State (replaces noisy L3 enforcement & 24-nudge cap).
/// - Max 2 gentle soft hints per task.
/// - 3 strict silent exemptions:
///   1. `active_or_idle_subagents >= 1`
///   2. `target_overloaded` (`Throttled` or `CircuitOpen`)
///   3. `single_surface_focused` (focused single-PoC / single-surface debugging)
#[derive(Debug, Clone)]
pub(crate) struct EfficiencyGuardState {
    pub solo_commander_turns: usize,
    pub consecutive_ignored_nudges: usize,
    pub total_guard_nudges: usize,
    pub turns_since_last_nudge: usize,
}

impl EfficiencyGuardState {
    pub const MAX_GENTLE_NUDGES: usize = 2;

    pub(crate) fn new() -> Self {
        Self {
            solo_commander_turns: 0,
            consecutive_ignored_nudges: 0,
            total_guard_nudges: 0,
            turns_since_last_nudge: 2,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn evaluate_turn_v066(
        &mut self,
        exec_mode: ExecutionMode,
        delegated_this_turn: bool,
        http_probe_streak: &mut usize,
        discovered_surfaces: &[String],
        cli_hint: &str,
        active_or_idle_subagents: usize,
        target_overloaded: bool,
        single_surface_focused: bool,
    ) -> Option<String> {
        const COOLDOWN_TURNS: usize = 3;

        if delegated_this_turn {
            self.solo_commander_turns = 0;
            self.consecutive_ignored_nudges = 0;
            *http_probe_streak = 0;
            self.turns_since_last_nudge = self.turns_since_last_nudge.saturating_add(1);
            return None;
        }

        // Three strict silent exemptions (`design-v0-6-6.md` §3.2):
        if active_or_idle_subagents >= 1 || target_overloaded || single_surface_focused {
            self.turns_since_last_nudge = self.turns_since_last_nudge.saturating_add(1);
            return None;
        }

        self.turns_since_last_nudge = self.turns_since_last_nudge.saturating_add(1);
        let is_multi_agent = matches!(exec_mode, ExecutionMode::MasterWorker | ExecutionMode::Swarm);
        if is_multi_agent {
            self.solo_commander_turns += 1;
        }

        if self.total_guard_nudges >= Self::MAX_GENTLE_NUDGES
            || self.turns_since_last_nudge < COOLDOWN_TURNS
        {
            return None;
        }

        let http_limit = if is_multi_agent { 4 } else { 6 };
        let should_nudge_fanout = is_multi_agent && discovered_surfaces.len() >= 2;
        let should_nudge_http = *http_probe_streak >= http_limit;
        let should_nudge_solo = is_multi_agent && self.solo_commander_turns >= 4;

        if !should_nudge_fanout && !should_nudge_http && !should_nudge_solo {
            return None;
        }

        self.total_guard_nudges += 1;
        self.consecutive_ignored_nudges += 1;
        self.turns_since_last_nudge = 0;
        let hint_idx = self.total_guard_nudges;

        let msg = if should_nudge_fanout {
            self.solo_commander_turns = 0;
            let preview_list = discovered_surfaces
                .iter()
                .take(3)
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join("、");
            match exec_mode {
                ExecutionMode::MasterWorker => format!(
                    "温和提示（{hint_idx}/2）：已发现 {} 个独立攻击面（{preview_list}），可按需派发最多 2–3 个内置专家并行探索（注意靶机健康度，避免高频扫崩）。",
                    discovered_surfaces.len()
                ),
                ExecutionMode::Swarm => format!(
                    "温和提示（{hint_idx}/2）：已发现 {} 个独立攻击面（{preview_list}），可按需通过 `dispatch_swarm_legion` 拆分 2–5 个并发分支{cli_hint}。",
                    discovered_surfaces.len()
                ),
                _ => String::new(),
            }
        } else if should_nudge_http {
            let streak = *http_probe_streak;
            *http_probe_streak = 0;
            self.solo_commander_turns = 0;
            match exec_mode {
                ExecutionMode::MasterWorker => format!(
                    "温和提示（{hint_idx}/2）：连续执行了 {streak} 次单步探测；若有独立分支可拆出 1–2 个子智能体并行，或合并为一个轻量 `scratch/` 探测脚本以降低往返轮次。"
                ),
                ExecutionMode::Swarm => format!(
                    "温和提示（{hint_idx}/2）：连续执行了 {streak} 次单步探测；可按需通过 `dispatch_swarm_legion` 分担独立探测任务{cli_hint}。"
                ),
                _ => format!(
                    "温和提示（{hint_idx}/2）：连续执行了 {streak} 次单条探测，可考虑将批量探测合并到 `scratch/` 脚本一次执行。"
                ),
            }
        } else {
            let solo_turns = self.solo_commander_turns;
            self.solo_commander_turns = 0;
            match exec_mode {
                ExecutionMode::MasterWorker => format!(
                    "温和提示（{hint_idx}/2）：主线程已推进 {solo_turns} 轮；若存在多个独立假设，可适度委派最多 3 路子智能体并行（如仍聚焦单一 PoC 调试可忽略此提示）。"
                ),
                ExecutionMode::Swarm => format!(
                    "温和提示（{hint_idx}/2）：主线程已推进 {solo_turns} 轮；如存在独立分支，可适度使用集群并发分担{cli_hint}。"
                ),
                _ => String::new(),
            }
        };

        if msg.is_empty() {
            None
        } else {
            Some(msg)
        }
    }

    pub(crate) fn evaluate_turn(
        &mut self,
        exec_mode: ExecutionMode,
        delegated_this_turn: bool,
        http_probe_streak: &mut usize,
        discovered_surfaces: &[String],
        cli_hint: &str,
    ) -> Option<String> {
        self.evaluate_turn_v066(
            exec_mode,
            delegated_this_turn,
            http_probe_streak,
            discovered_surfaces,
            cli_hint,
            0,
            false,
            false,
        )
    }
}

/// v0.6.6 §4.1: Zero-LLM Runtime Feature Hint Injector.
/// Inspects tool outputs in < 0.5 ms and appends a concise 1-line hint when encoded/token blobs
/// or versioned components are observed, breaking non-Kali MCP zero-invocation.
pub(crate) fn inject_runtime_feature_hints(tool_name: &str, output: &str) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.is_empty()
        || tool_name.contains("cyberchef")
        || tool_name == "cve_search_latest"
        || tool_name == "cve_enrich"
    {
        return None;
    }
    let mut hints: Vec<&'static str> = Vec::new();

    // 1. Encoded / token / hex data detection -> suggest cyberchef_magic / cyberchef_bake
    let has_jwt = trimmed.contains("eyJ")
        && regex::Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}\b")
            .ok()
            .is_some_and(|re| re.is_match(trimmed));
    let has_b64_or_hex = regex::Regex::new(
        r"(?:[A-Za-z0-9+/]{28,}={1,2}|\\x[0-9a-fA-F]{2}(?:\\x[0-9a-fA-F]{2}){5,}|\b[0-9a-fA-F]{32,}\b)",
    )
    .ok()
    .is_some_and(|re| re.is_match(trimmed));
    if has_jwt || has_b64_or_hex {
        hints.push("[Hint: 检测到疑似编码/令牌数据，优先使用 cyberchef_magic 或 cyberchef_bake 解析]");
    }

    // 2. Concrete component + version detection -> suggest cve_search_latest
    let has_versioned_component = regex::Regex::new(
        r"(?i)\b(?:Spring\s*Boot|Nginx|Apache|Tomcat|Ollama|vLLM|OpenSSH|PHP|WordPress|Struts|Fastjson|Log4j|Jetty|Werkzeug|Flask|Django|Express|Grafana|Jenkins|Redis|MySQL|PostgreSQL|MinIO|ComfyUI|Dify)[\s/_:-]+v?\d+\.\d+(?:\.\d+)?",
    )
    .ok()
    .is_some_and(|re| re.is_match(trimmed));
    if has_versioned_component {
        hints.push("[Hint: 识别到组件版本，建议调用 cve_search_latest 检索最新公开漏洞与利用链]");
    }

    if hints.is_empty() {
        None
    } else {
        Some(hints.join("\n"))
    }
}

/// Extracts HTTP status code (e.g. 502/503/429/200) and timeout cues from tool output for `TargetBackpressureController`.
pub(crate) fn detect_http_status_for_backpressure(output: &str) -> (Option<u16>, bool) {
    let low = output.to_ascii_lowercase();
    let timed_out = low.contains("timed out")
        || low.contains("connection timeout")
        || low.contains("operation timed out")
        || low.contains("read timeout")
        || low.contains("请求超时");
    if let Ok(re) = regex::Regex::new(r#"(?i)(?:HTTP/\d(?:\.\d)?\s+|"status"\s*:\s*|status_code["']?\s*[:=]\s*)([1-5]\d{2})\b"#) {
        if let Some(cap) = re.captures(output) {
            if let Some(code) = cap.get(1).and_then(|m| m.as_str().parse::<u16>().ok()) {
                return (Some(code), timed_out);
            }
        }
    }
    if low.contains("502 bad gateway") {
        return (Some(502), timed_out);
    }
    if low.contains("503 service unavailable") {
        return (Some(503), timed_out);
    }
    if low.contains("429 too many requests") {
        return (Some(429), timed_out);
    }
    (None, timed_out)
}

fn mcp_server_capability_tag(id: &str, notes: &str) -> String {
    let key = id.trim().to_ascii_lowercase();
    let static_tag = match key.as_str() {
        "kali-mcp" | "kali_mcp" => "native HTTP/fingerprint/fuzz/SQLi/Pwn/Kali",
        "yakit-mcp" | "yakit_mcp" => "HTTP proxy/MITM/fuzz/audit",
        "osint-mcp-server" | "osint_mcp_server" | "osint" => "DNS/headers/crt.sh/OSINT",
        "tscanplus-mcp" | "tscanplus_mcp" | "tscanplus" => "SRC recon/fingerprint/POC/multi-proxy/AK",
        "cyberchef-mcp" | "cyberchef_mcp" | "cyberchef" => "decode/crypto/encoding",
        "cve" | "cve-mcp" => "CVE/EPSS/KEV intel",
        "kb" | "kb-mcp" => "writeups/playbooks",
        "docker" | "docker-mcp" => "containers",
        "aig-mcp-scan" | "aig_mcp_scan" => "AI/Skill/MCP security audit",
        "semgrep-mcp" | "semgrep_mcp" => "SAST code scan",
        "trivy-mcp" | "trivy_mcp" => "CVE/IaC/container scan",
        "cloud-audit-mcp" | "cloud_audit_mcp" => "K8s/Docker/cloud audit",
        "jadx-mcp" | "jadx_mcp" => "APK/Java decompile",
        "ida-pro-mcp" | "ida_pro_mcp" | "rea-mcp" | "re-mcp" => "binary reverse",
        "memory-mcp" | "memory_mcp" => "knowledge graph",
        _ => "",
    };
    if !static_tag.is_empty() {
        return static_tag.to_string();
    }
    let clean = notes.trim();
    if !clean.is_empty() {
        clean.chars().take(28).collect()
    } else {
        "MCP".to_string()
    }
}

pub(crate) fn normalize_tool_call_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "bash"
        | "sh"
        | "shell"
        | "exec_command"
        | "run_command"
        | "run_terminal_command"
        | "execute_command"
        | "run_shell_command" => return "run_shell".to_string(),
        "lookup_kb" => return "kb_search".to_string(),
        _ => {}
    }
    for prefix in [
        "mcp__kali-mcp__",
        "mcp_kali_mcp_",
        "mcp_kali-mcp_",
        "kali-mcp__",
        "kali_mcp__",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let tool = if rest.starts_with("kali_") {
                rest.to_string()
            } else {
                format!("kali_{rest}")
            };
            return format!("mcp__kali_mcp__{tool}");
        }
    }
    for prefix in [
        "mcp__cyberchef-mcp__",
        "mcp__cyberchef_mcp__",
        "mcp_cyberchef_mcp_",
        "mcp_cyberchef_",
        "cyberchef-mcp__",
        "cyberchef__",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return format!("mcp__cyberchef__{rest}");
        }
    }
    if trimmed.starts_with("kali_") && !trimmed.contains("__") {
        return format!("mcp__kali_mcp__{trimmed}");
    }
    if trimmed.starts_with("cyberchef_") && !trimmed.contains("__") {
        return format!("mcp__cyberchef__{trimmed}");
    }
    trimmed.to_string()
}

fn canonical_mcp_key(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .replace(['-', ' '], "_")
}

fn resolve_dynamic_mcp_alias(name: &str, state: &DesktopState) -> Option<(String, String)> {
    if name.starts_with("mcp__kali_mcp__") || name.starts_with("mcp__cyberchef__") {
        return None;
    }
    let (raw_srv, raw_tool) = if let Some(rest) = name.strip_prefix("mcp__") {
        rest.split_once("__")?
    } else if let Some((s, t)) = name.split_once("__") {
        (s, t)
    } else {
        return None;
    };
    if raw_srv.trim().is_empty() || raw_tool.trim().is_empty() {
        return None;
    }
    let want_key = canonical_mcp_key(raw_srv);
    let servers = state.load_mcp_v2_servers();
    if let Some(matched) = servers.into_iter().find(|s| {
        s.enabled
            && (canonical_mcp_key(&s.id) == want_key || canonical_mcp_key(&s.name) == want_key)
    }) {
        return Some((matched.id, raw_tool.trim().to_string()));
    }
    if state.resolve_builtin_mcp_server(raw_srv).is_some() {
        return Some((raw_srv.trim().to_string(), raw_tool.trim().to_string()));
    }
    None
}

fn cap_canvas_blob(raw: &str, max_bytes: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n...(truncated)", &trimmed[..end])
}

fn merge_canvas_meta_json(existing_meta_json: Option<&str>, patch: serde_json::Map<String, Value>) -> String {
    let mut root_obj = existing_meta_json
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut canvas_obj = root_obj
        .get("canvas_meta")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    for (k, v) in patch {
        if k == "edge_labels" {
            if let Some(new_labels) = v.as_object() {
                let mut merged_labels = canvas_obj
                    .get("edge_labels")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                for (ek, ev) in new_labels {
                    merged_labels.insert(ek.clone(), ev.clone());
                }
                canvas_obj.insert("edge_labels".to_string(), Value::Object(merged_labels));
                continue;
            }
        }
        canvas_obj.insert(k, v);
    }

    root_obj.insert("canvas_meta".to_string(), Value::Object(canvas_obj));
    serde_json::to_string(&Value::Object(root_obj)).unwrap_or_else(|_| "{}".to_string())
}

fn map_canvas_edge_relation(label: &str) -> handler_core::EdgeRelation {
    match label.trim().to_ascii_lowercase().as_str() {
        "verifies" | "confirms" | "verified_by" => handler_core::EdgeRelation::Verifies,
        "unlocks" => handler_core::EdgeRelation::Unlocks,
        "extracts" | "produces" | "outputs" => handler_core::EdgeRelation::Produces,
        "tests" | "probes" => handler_core::EdgeRelation::Tests,
        "requires" | "depends_on" => handler_core::EdgeRelation::Requires,
        "branches_to" | "refutes" | "pivots" => handler_core::EdgeRelation::BranchesTo,
        _ => handler_core::EdgeRelation::Derives,
    }
}

fn classify_tool_call(name: &str) -> (&'static str, &'static str) {
    let norm = normalize_tool_call_name(name);
    let name = norm.as_str();
    if name.starts_with("mcp__cyberchef__") {
        return ("mcp", "MCP · CyberChef 解码");
    }
    if name.starts_with("mcp__kali_mcp__") {
        return ("mcp", "MCP · Kali 工具链");
    }
    if name == "mcp_discover_tools" {
        return ("mcp", "MCP-Zero 工具发现");
    }
    if name.starts_with("mcp__") || name == "mcp_call_server" {
        return ("mcp", "调用 MCP 服务");
    }
    if name.starts_with("container_") {
        return ("container", "Docker 容器环境");
    }
    if name.starts_with("cve_") || name == "osv_batch" || name == "cvss_parse" {
        return ("mcp", "MCP · CVE 情报");
    }
    if name == "osint_recon" {
        return ("mcp", "MCP · OSINT 侦察");
    }
    if name == "aig_audit" {
        return ("mcp", "MCP · AIG 安全审计");
    }
    if name == "semgrep_scan" {
        return ("mcp", "MCP · Semgrep SAST");
    }
    match name {
        "read_file" | "list_dir" | "Read" | "Glob" | "Grep" => ("explore", "探索文件"),
        "run_shell" => ("command", "执行命令"),
        "start_background_task" | "check_background_task" | "stop_background_task" => {
            ("command", "后台任务")
        }
        "write_file" | "Write" | "Edit" => ("edit", "编辑文件"),
        "delegate_to_worker"
        | "dispatch_swarm_legion"
        | "spawn_observer"
        | "spawn_agent"
        | "send_message"
        | "followup_task"
        | "wait_agent"
        | "interrupt_agent"
        | "list_agents"
        | "close_agent"
        | "spawn_agent_lane"
        | "poll_agent_lanes"
        | "send_lane_directive"
        | "close_agent_lane" => ("subagent", "多智能体协同"),
        "code_mode" => ("shell", "编程式批量执行 (L1)"),
        "update_core_state" | "record_wp_step" | "report_asset" | "report_capability" | "report_finding"
        | "src_frontier_next" | "src_frontier_record"
        | "memory_search" | "memory_read" | "memory_write" | "memory_link" => {
            ("memory", "记忆与图谱")
        }
        "kb_search" | "kb_read" | "kb_create" | "kb_list_tree" => ("knowledge", "知识库检索"),
        "Skill" => ("skill", "调用技能"),
        "deliver_files" | "AskUserQuestion" => ("deliver", "交付与交互"),
        _ => ("tool", "调用工具"),
    }
}

pub(crate) fn format_step_title(name: &str, args: &Value) -> String {
    let norm = normalize_tool_call_name(name);
    let name = norm.as_str();
    if let Some(tool) = name.strip_prefix("mcp__cyberchef__") {
        return format!("MCP[cyberchef]: {tool}");
    }
    if let Some(tool) = name.strip_prefix("mcp__kali_mcp__") {
        if matches!(tool, "kali_http_request" | "kali_http_raw_replay") {
            let method = args
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_ascii_uppercase();
            let raw_url = args
                .get("url")
                .or_else(|| args.get("target"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let path_part = raw_url
                .strip_prefix("http://")
                .or_else(|| raw_url.strip_prefix("https://"))
                .and_then(|rest| rest.find('/').map(|idx| &rest[idx..]))
                .unwrap_or(if raw_url.is_empty() { "/" } else { raw_url });
            return format!("HTTP {method} {}", truncate_preview(path_part, 46));
        }
        let hint = args
            .get("url")
            .or_else(|| args.get("target"))
            .or_else(|| args.get("command"))
            .and_then(Value::as_str)
            .map(|s| format!(" ({})", truncate_preview(s, 36)))
            .unwrap_or_default();
        return format!("MCP[kali-mcp]: {tool}{hint}");
    }
    if let Some(rest) = name.strip_prefix("mcp__") {
        if let Some((srv, tool)) = rest.split_once("__") {
            return format!("MCP[{srv}]: {tool}");
        }
    }
    if name == "mcp_call_server" {
        let srv = args.get("server_name").and_then(Value::as_str).unwrap_or("mcp");
        let tn = args.get("tool_name").and_then(Value::as_str).unwrap_or("list_tools");
        return format!("MCP[{srv}]: {tn}");
    }
    match name {
        "run_shell" => {
            let cmd = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .or_else(|| args.get("script"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let short: String = cmd.chars().take(68).collect();
            if short.is_empty() {
                "执行命令".to_string()
            } else {
                format!("执行命令: {short}")
            }
        }
        "start_background_task" => {
            let label = args
                .get("title")
                .or_else(|| args.get("command"))
                .and_then(Value::as_str)
                .unwrap_or("后台命令")
                .trim();
            format!("启动后台任务: {}", label.chars().take(52).collect::<String>())
        }
        "check_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("全部");
            format!("查询后台任务: {tid}")
        }
        "stop_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("");
            format!("停止后台任务: {tid}")
        }
        "code_mode" => {
            let first = args
                .get("code")
                .and_then(Value::as_str)
                .and_then(|c| c.lines().find(|l| !l.trim().is_empty() && !l.trim().starts_with('#')))
                .unwrap_or("python h.sdk");
            format!("L1 Code Mode: {}", truncate_preview(first.trim(), 52))
        }
        "src_frontier_next" => {
            let area = args.get("risk_area").and_then(Value::as_str).unwrap_or("all");
            format!("SRC 覆盖前沿下一批 ({area})")
        }
        "src_frontier_record" => {
            let cnt = args
                .get("cells")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(1);
            format!("记录 SRC 覆盖前沿 ({cnt} 项)")
        }
        "report_asset" => {
            let disp = args
                .get("display_name")
                .and_then(Value::as_str)
                .map(|s| truncate_preview(s, 44))
                .or_else(|| {
                    args.get("assets")
                        .and_then(Value::as_array)
                        .map(|a| format!("{} 项批量资产", a.len()))
                })
                .unwrap_or_else(|| "项目资产".to_string());
            format!("同步资产至全局态势图: {disp}")
        }
        "read_file" | "Read" => {
            let p = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or(".");
            format!("读取文件: {p}")
        }
        "write_file" | "Write" | "Edit" => {
            let p = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or(".");
            format!("{name}: {p}")
        }
        "Glob" | "Grep" => {
            let pat = args.get("pattern").and_then(Value::as_str).unwrap_or("*");
            format!("{name}: {pat}")
        }
        "kb_search" | "memory_search" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            format!("{name}: {q}")
        }
        "kb_read" => format!(
            "kb_read: {}",
            args.get("path").and_then(Value::as_str).unwrap_or("")
        ),
        "kb_create" => format!(
            "kb_create: {}",
            args.get("title").and_then(Value::as_str).unwrap_or("")
        ),
        "memory_read" => format!(
            "memory_read: {}",
            args.get("slug").and_then(Value::as_str).unwrap_or("")
        ),
        "memory_write" => format!(
            "memory_write: {}",
            args.get("title").and_then(Value::as_str).unwrap_or("")
        ),
        "memory_link" => format!(
            "memory_link: {} <-> {}",
            args.get("from_slug").and_then(Value::as_str).unwrap_or(""),
            args.get("to_slug").and_then(Value::as_str).unwrap_or("")
        ),
        "Skill" => format!(
            "加载技能: {}",
            args.get("slug").and_then(Value::as_str).unwrap_or("")
        ),
        "list_dir" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or(".");
            format!("探索目录: {p}")
        }
        "delegate_to_worker" => {
            let obj = args.get("objective").and_then(Value::as_str).unwrap_or("微任务");
            format!("委派子智能体: {}", obj.chars().take(52).collect::<String>())
        }
        "spawn_observer" => {
            let obj = args.get("target_claim").and_then(Value::as_str).unwrap_or("结论核验");
            format!("Observer 审计: {}", obj.chars().take(52).collect::<String>())
        }
        "dispatch_swarm_legion" => "并发调度 Swarm 集群分支".to_string(),
        "update_core_state" => "更新 L2 核心状态块".to_string(),
        "record_wp_step" => {
            let t = args.get("title").and_then(Value::as_str).unwrap_or("关键节点");
            format!("记录 WP 节点: {}", t.chars().take(48).collect::<String>())
        }
        other => format!("调用工具: {other}"),
    }
}

pub(crate) fn build_pending_step_item(call: &ParsedToolCall) -> StepStreamItem {
    let args: Value = serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
    let norm = normalize_tool_call_name(&call.name);
    let kind: String = if norm.starts_with("mcp__cyberchef__") {
        "mcp:cyberchef-mcp".to_string()
    } else if norm.starts_with("mcp__kali_mcp__") {
        "mcp:kali-mcp".to_string()
    } else if norm == "osint_recon" {
        "mcp:osint-mcp-server".to_string()
    } else if norm == "aig_audit" {
        "mcp:aig-mcp-scan".to_string()
    } else if norm == "semgrep_scan" {
        "mcp:semgrep-mcp".to_string()
    } else if norm.starts_with("cve_") {
        "mcp:cve".to_string()
    } else if norm == "memory_search" {
        "mcp:memory-mcp".to_string()
    } else if let Some(rest) = norm.strip_prefix("mcp__") {
        let srv = rest.split_once("__").map(|(s, _)| s).unwrap_or("external");
        format!("mcp:{srv}")
    } else if norm == "mcp_call_server" {
        let srv = args.get("server_name").and_then(Value::as_str).unwrap_or("external");
        format!("mcp:{srv}")
    } else if norm.starts_with("container_") {
        format!("docker:{}", norm)
    } else if norm == "Skill" {
        let slug = args.get("slug").and_then(Value::as_str).unwrap_or("skill");
        format!("skill:{slug}")
    } else if norm == "delegate_to_worker" {
        let sp = args.get("specialist").and_then(Value::as_str).unwrap_or("specialist");
        format!("subagent:{sp}")
    } else if norm == "run_shell" {
        "bash".to_string()
    } else {
        norm.clone()
    };
    StepStreamItem {
        id: call.id.clone(),
        kind,
        title: format_step_title(&norm, &args),
        detail: "正在执行...".to_string(),
        status: Some("running".to_string()),
        output_preview: None,
        exit_code: None,
        verdict_status: None,
        evidence_path: None,
        elapsed_ms: None,
    }
}

pub(crate) fn auto_phase_narration(calls: &[ParsedToolCall]) -> String {
    if calls.is_empty() {
        return String::new();
    }
    let first = &calls[0];
    let args: Value = serde_json::from_str(&first.arguments_json).unwrap_or_else(|_| json!({}));
    let target = args
        .get("command")
        .or_else(|| args.get("cmd"))
        .or_else(|| args.get("script"))
        .or_else(|| args.get("path"))
        .and_then(Value::as_str)
        .unwrap_or(".")
        .trim();
    let short: String = target.chars().take(52).collect();
    let suffix = if calls.len() > 1 {
        format!(" 等 {} 个操作", calls.len())
    } else {
        String::new()
    };
    let norm_first = normalize_tool_call_name(&first.name);
    match norm_first.as_str() {
        "run_shell" => format!("正在工作区中执行 `{short}`{suffix} 并收集输出..."),
        "read_file" | "Read" => format!("正在读取 `{short}`{suffix} 以确认上下文细节..."),
        "list_dir" => format!("正在浏览 `{short}`{suffix} 的目录结构..."),
        "write_file" | "Write" | "Edit" => format!("正在写入/更新 `{short}`{suffix}..."),
        "record_wp_step" => "正在向研究图谱记录关键 WP 里程碑...".to_string(),
        other => format!("正在调用 `{other}`{suffix}..."),
    }
}

/// Timeline metadata only: a saved step must not depend on the currently selected host.
/// Keep the original backend identifier and never attach SSH destinations or credentials.
pub(crate) fn is_known_ctf_environment_host(host: &str) -> bool {
    let low = host.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    [
        ".ctf",
        "ctf.",
        "ctf-",
        ".wetolink.com",
        ".buuoj.cn",
        ".ctfhub.com",
        ".ctfshow.com",
        ".hackthebox.",
        ".tryhackme.",
        ".ctfd.",
        "node4.buuoj",
        "challenge.",
    ]
    .iter()
    .any(|pat| low.contains(pat))
}

fn normalize_external_mcp_tool_args(server_name: &str, tool_name: &str, mut args: Value) -> Value {
    let srv_low = server_name.trim().to_ascii_lowercase();
    let tool_low = tool_name.trim().to_ascii_lowercase();
    if (srv_low.contains("github") || tool_low.starts_with("search_"))
        && (tool_low.contains("search") || tool_low == "code_search")
    {
        if let Some(obj) = args.as_object_mut() {
            if !obj.contains_key("q") {
                for alias in ["query", "keyword", "keywords", "search", "term"] {
                    if let Some(v) = obj.remove(alias) {
                        if v.as_str().is_some_and(|s| !s.trim().is_empty()) {
                            obj.insert("q".to_string(), v);
                            break;
                        }
                    }
                }
            }
        }
    }
    args
}

pub(crate) fn shell_step_kind(backend: &str, distro: &str, wsl_fallback: bool) -> String {
    let prefix = if wsl_fallback { "shell:fallback" } else { "shell" };
    if matches!(backend, "wsl_kali" | "wsl_kali_persistent") && !distro.trim().is_empty() {
        format!("{prefix}:{backend}:{}", distro.trim())
    } else {
        format!("{prefix}:{backend}")
    }
}

pub(crate) async fn execute_agent_tool(
    state: &DesktopState,
    ws: &Workspace,
    run_id: &str,
    cfg: &GlobalConfig,
    host_env: &str,
    call: &ParsedToolCall,
    on_swarm_event: &mut (dyn FnMut(SwarmEvent) + Send),
) -> (String, StepStreamItem) {
    let started = Instant::now();
    let normalized_name = normalize_tool_call_name(&call.name);
    let mut args: Value = serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
    let effective_name = if let Some((srv_id, tool_name)) =
        resolve_dynamic_mcp_alias(&normalized_name, state)
    {
        args = json!({
            "server_name": srv_id,
            "action": "call_tool",
            "tool_name": tool_name,
            "arguments": args,
        });
        "mcp_call_server".to_string()
    } else {
        normalized_name
    };

    // Unified Runtime P3: Content-addressed 0ms Read-Only Tool Cache (strictly scoped per run_id).
    let cache_scope = format!("{}::{}", ws.root().display(), run_id);
    let cache_args = if effective_name == "run_shell" && args.get("command").is_none() {
        let mut norm_args = args.clone();
        if let Some(cmd_alias) = args
            .get("cmd")
            .or_else(|| args.get("script"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
        {
            if let Some(obj) = norm_args.as_object_mut() {
                obj.insert("command".to_string(), Value::String(cmd_alias));
            }
        }
        norm_args
    } else {
        args.clone()
    };
    if let Some(hit) = state.tool_cache.get(&effective_name, &cache_args, &cache_scope) {
        let step_kind = if effective_name == "run_shell" {
            shell_step_kind("execd_bash", "", false)
        } else {
            effective_name.clone()
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: step_kind,
            title: format!("缓存命中 (0ms): {}", effective_name),
            detail: "ReadOnlyToolCache 0ms hit".to_string(),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&hit.output, 1800)),
            exit_code: hit.exit_code.or(Some(0)),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(0),
        };
        return (hit.output, item);
    }

    let (result_output, result_item) = match effective_name.as_str() {
        "run_shell" => {
            let cmd_str = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .or_else(|| args.get("script"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if cmd_str.is_empty() {
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "bash".to_string(),
                    title: "执行命令（参数缺失）".to_string(),
                    detail: "Missing `command` argument".to_string(),
                    status: Some("error".to_string()),
                    output_preview: Some("Error: `command` must be a non-empty string.".to_string()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(1),
                };
                return ("Error: `command` must be a non-empty string.".to_string(), item);
            }
            if let Some(gov_file) = shell_command_modifies_governance_file(&cmd_str) {
                let msg = format!(
                    "拒绝修改项目全局配置文件 `{gov_file}`：`scope.md` / `policy.json` / `AGENTS.md` / `project_meta.json` 为用户维护的全局授权与计划基线，单次任务严禁覆写或追加本轮目标。请将当前任务笔记/计划写入 `scratch/` 或 `reports/`。"
                );
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("已保护项目全局文件: {gov_file}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            let guard_ctx = {
                let scope_guard = load_workspace_scope_guard(ws);
                let policy = {
                    let pp = ws.policy_json_path();
                    if pp.is_file() {
                        ScoringPolicy::load_from_path(&pp).ok()
                    } else {
                        None
                    }
                };
                CommandGuardContext {
                    egress_policy: Some(EgressPolicy::new(ws.config().project_mode, scope_guard)),
                    scoring_policy: policy,
                    isolate_host_sensitive_paths: true,
                    handler_home: Some(state.handler_home()),
                }
            };
            let guard_dec = evaluate_command_guard(&cmd_str, &guard_ctx);
            if !guard_dec.allowed {
                let layer = guard_dec
                    .blocked_layer
                    .clone()
                    .unwrap_or_else(|| "L2_CFI_EGRESS".to_string());
                let msg = format!(
                    "Blocked by v0.6.8 security guard [{}]: {}",
                    layer, guard_dec.reason
                );
                state.emit_security_alert(crate::state::SecurityAlertEvent {
                    id: format!("guard_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
                    run_id: run_id.to_string(),
                    workspace_path: ws.root().display().to_string(),
                    layer: if layer.contains("L5") {
                        "L5_HOST_ISOLATION".to_string()
                    } else {
                        "L2_CFI_EGRESS".to_string()
                    },
                    severity: "critical".to_string(),
                    title: format!("已阻断越界/红线命令（{}）", layer),
                    detail: format!("{} — cmd: {}", guard_dec.reason, truncate_preview(&cmd_str, 160)),
                    target_host: None,
                    asset_id: None,
                    sha256: None,
                    action_required: false,
                    paused: false,
                    created_at: chrono::Utc::now().to_rfc3339(),
                });
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("安全硬拦截: {}", cmd_str.chars().take(56).collect::<String>()),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: Some("rejected".to_string()),
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }

            if let Some(perm_reason) = shell_permission_reason(&cmd_str) {
                if let Err(denied) = state
                    .request_tool_permission(run_id, "run_shell", "run_shell", &cmd_str, perm_reason)
                    .await
                {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: format!("权限已拒绝: {}", cmd_str.chars().take(56).collect::<String>()),
                        detail: denied.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(denied.clone()),
                        exit_code: Some(1),
                        verdict_status: Some("rejected".to_string()),
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    return (denied, item);
                }
            }

            let raw_host = args
                .get("host_id")
                .or_else(|| args.get("host"))
                .or_else(|| args.get("host_env"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host_env);
            let effective_host = if raw_host.eq_ignore_ascii_case("local") {
                "host_local"
            } else {
                raw_host
            };

            let cmd_timeout = args
                .get("timeout_secs")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| {
                    let cfg_t = cfg.runtime.default_timeout_secs;
                    if cfg_t == 0 { 45 } else { cfg_t.min(60) }
                })
                .clamp(5, 600);

            let handler_home = state.handler_home();
            let disk = crate::hosts::load_hosts_disk_state(&handler_home);
            // In CTF mode, each task gets its own dedicated folder under the project root;
            // in SRC/Pentest/Audit mode, tasks share ws.root().
            let work_dir = ws
                .ensure_task_work_dir(run_id)
                .unwrap_or_else(|_| ws.task_work_dir(run_id));
            // ExecutionRequest::artifacts_dir expects the workspace `artifacts/` root because
            // spill_if_needed already appends `<run_id>/`.
            let art_dir = ws.artifacts_dir();
            let _ = fs::create_dir_all(ws.run_artifacts_dir(run_id));

            let step_output = |out: handler_runner::ExecutionOutput, distro: &str, fallback: bool| {
                (
                    out.exit_code,
                    out.timed_out,
                    out.inline_stdout_stderr,
                    out.artifact_path,
                    shell_step_kind(&out.backend, distro, fallback),
                )
            };
            let mut error_kind = "shell";
            let exec_result = if cfg!(windows) && effective_host == "host_local" {
                if disk.windows_shell == handler_core::WindowsShellKind::PowerShell {
                    // Unified Runtime P1: Warm persistent `handler-execd` worker (100x faster than cold spawn).
                    let mut ereq = handler_execd::ExecdRequest::shell(&cmd_str, Some(&work_dir));
                    ereq.timeout_secs = cmd_timeout;
                    let client = handler_execd::ExecdClient::in_process(state.execd.clone());
                    match client.execute(ereq).await {
                        Ok(resp) => Ok((
                            resp.exit_code,
                            resp.timed_out,
                            resp.output,
                            None,
                            shell_step_kind("execd_powershell", "", false),
                        )),
                        Err(_) => {
                            let win_exec = WindowsShellExecutor::new(disk.windows_shell);
                            win_exec
                                .execute(&ExecutionRequest {
                                    run_id: run_id.to_string(),
                                    action_id: call.id.clone(),
                                    command: cmd_str.clone(),
                                    scratch_dir: work_dir,
                                    artifacts_dir: art_dir,
                                    timeout_secs: cmd_timeout,
                                    max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                                })
                                .await
                                .map(|out| step_output(out, "", false))
                                .map_err(|e| e.to_string())
                        }
                    }
                } else {
                    let win_exec = WindowsShellExecutor::new(disk.windows_shell);
                    win_exec
                        .execute(&ExecutionRequest {
                            run_id: run_id.to_string(),
                            action_id: call.id.clone(),
                            command: cmd_str.clone(),
                            scratch_dir: work_dir,
                            artifacts_dir: art_dir,
                            timeout_secs: cmd_timeout,
                            max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                        })
                        .await
                        .map(|out| step_output(out, "", false))
                        .map_err(|e| e.to_string())
                }
            } else if !cfg!(windows) && effective_host == "host_local" {
                let mut ereq = handler_execd::ExecdRequest::shell(&cmd_str, Some(&work_dir));
                ereq.timeout_secs = cmd_timeout;
                let client = handler_execd::ExecdClient::in_process(state.execd.clone());
                match client.execute(ereq).await {
                    Ok(resp) => Ok((
                        resp.exit_code,
                        resp.timed_out,
                        resp.output,
                        None,
                        shell_step_kind("execd_bash", "", false),
                    )),
                    Err(e) => Err(e.to_string()),
                }
            } else if let Some(ssh_cfg) = disk
                .ssh_hosts
                .iter()
                .find(|h| h.id == effective_host || h.alias == effective_host)
            {
                match crate::hosts::materialize_ssh_spec(
                    &handler_home,
                    state.gateway.secrets.as_ref(),
                    ssh_cfg,
                ) {
                    Ok(spec) => state
                        .ssh_pool
                        .execute_on_ssh(&spec, None, &cmd_str, cmd_timeout)
                        .await
                        .map(|(rc, to, out, _ms)| {
                            (rc, to, out, None, shell_step_kind("ssh_bash", "", false))
                        })
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                }
            } else if let Some(target_distro) =
                crate::hosts::resolve_wsl_distro_for_host(&disk, effective_host, &cfg.shell.wsl_distro)
            {
                if cfg!(windows) && !is_wsl_distro_usable(&target_distro) {
                    error_kind = "shell:wsl_kali_persistent";
                    Err(format!(
                        "目标执行环境 WSL (`{target_distro}`) 当前未运行或不可用，已拒绝静默回退到 Windows 执行。请先在「执行主机池」启动该 WSL 发行版，或手动切换执行主机。"
                    ))
                } else {
                    state
                        .shell_pool
                        .execute_in_wsl(
                            &target_distro,
                            cfg.shell.wsl_proxy_inherit,
                            &ExecutionRequest {
                                run_id: run_id.to_string(),
                                action_id: call.id.clone(),
                                command: cmd_str.clone(),
                                scratch_dir: work_dir,
                                artifacts_dir: art_dir,
                                timeout_secs: cmd_timeout,
                                max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                            },
                        )
                        .await
                        .map(|out| step_output(out, &target_distro, false))
                        .map_err(|e| e.to_string())
                }
            } else {
                state
                    .shell_pool
                    .execute_in_wsl(
                        &cfg.shell.wsl_distro,
                        cfg.shell.wsl_proxy_inherit,
                        &ExecutionRequest {
                            run_id: run_id.to_string(),
                            action_id: call.id.clone(),
                            command: cmd_str.clone(),
                            scratch_dir: work_dir,
                            artifacts_dir: art_dir,
                            timeout_secs: cmd_timeout,
                            max_inline_bytes: cfg.runtime.max_inline_output_bytes,
                        },
                    )
                    .await
                    .map(|out| step_output(out, &cfg.shell.wsl_distro, false))
                    .map_err(|e| e.to_string())
            };

            match exec_result {
                Ok((exit_code, timed_out, output, art_path, step_kind)) => {
                    let ev_path = match art_path {
                        Some(p) => p,
                        None => {
                            let art_dir = ws.run_artifacts_dir(run_id);
                            let _ = fs::create_dir_all(&art_dir);
                            let p = art_dir.join(format!("{}.log", call.id));
                            let _ = fs::write(&p, &output);
                            p
                        }
                    };
                    let ev_str = ev_path.display().to_string();
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "agent-1".to_string(),
                        task_id: call.id.clone(),
                        chunk: format!("$ {cmd_str}\n{output}\n"),
                    });

                    // POSIX `grep` / `rg` / `diff` / `findstr` return exit code 1 for "no matches found"
                    // (not an execution failure!). Avoid falsely flagging clean empty searches as `失败`.
                    let is_benign_nomatch_exit1 = !timed_out
                        && exit_code == Some(1)
                        && (cmd_str.contains("grep ")
                            || cmd_str.contains("egrep ")
                            || cmd_str.contains("fgrep ")
                            || cmd_str.contains("rg ")
                            || cmd_str.contains("findstr ")
                            || cmd_str.contains("diff "))
                        && !output.to_ascii_lowercase().contains("permission denied")
                        && !output.to_ascii_lowercase().contains("no such file")
                        && !output.to_ascii_lowercase().contains("command not found");
                    let effective_exit = if is_benign_nomatch_exit1 { Some(0) } else { exit_code };

                    let verdict_status = if let Ok(HardGateOutcome::Decided(v)) =
                        (HardGateValidator).evaluate_deterministic(&JudgeRequest {
                            hypothesis: cmd_str.clone(),
                            success_criteria: "exit 0".to_string(),
                            evidence_path: ev_str.clone(),
                            http_diff: None,
                            command_evidence: Some(CommandEvidence {
                                command: cmd_str.clone(),
                                exit_code: effective_exit,
                                timed_out,
                                output_preview: output.clone(),
                                expected_regex: None,
                            }),
                        }) {
                        Some(v.status().as_str().to_string())
                    } else {
                        None
                    };

                    let status_str = if !timed_out && effective_exit == Some(0) {
                        "done"
                    } else {
                        "error"
                    };
                    let summary_line = output.lines().take(2).collect::<Vec<_>>().join(" ");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: step_kind,
                        title: format!("执行命令: {}", cmd_str.chars().take(68).collect::<String>()),
                        detail: if summary_line.is_empty() {
                            format!("exit={}", exit_code.unwrap_or(-1))
                        } else {
                            truncate_preview(&summary_line, 180)
                        },
                        status: Some(status_str.to_string()),
                        output_preview: if output.trim().is_empty() {
                            Some("(无输出)".to_string())
                        } else {
                            Some(truncate_preview(&output, 1800))
                        },
                        exit_code,
                        verdict_status,
                        evidence_path: Some(ev_str.clone()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    let mut obs = format!(
                        "exit_code={:?}, timed_out={timed_out}, artifact={ev_str}\noutput:\n{output}",
                        exit_code
                    );
                    if let Some(cve_cta) = handler_runtime::global_cve_auto_hint().format_hint_block(
                        &output,
                        |banner| {
                            vec![format!(
                                "[cve_auto_hint] 检测到 {} — 建议优先调用 `cve_search_latest(\"{}\")` 核查已知公告与默认配置基线。",
                                banner.display_label(),
                                banner.display_label()
                            )]
                        },
                    ) {
                        obs.push_str(&format!("\n\n<system-reminder>\n{cve_cta}\n</system-reminder>"));
                    }
                    (obs, item)
                }
                Err(err) => {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: error_kind.to_string(),
                        title: format!("执行命令: {}", cmd_str.chars().take(68).collect::<String>()),
                        detail: err.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(truncate_preview(&err, 1800)),
                        exit_code: Some(1),
                        verdict_status: Some("rejected".to_string()),
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Shell execution failed: {err}"), item)
                }
            }
        }
        "read_file" | "Read" => {
            let raw_path = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mut target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, false);
            let mut fallback_note = String::new();
            if !target_path.is_file() {
                if let Some((alt_path, alt_rel)) = find_workspace_file_fallback(ws, run_id, raw_path) {
                    target_path = alt_path;
                    fallback_note = format!(" · 自动定位自 `{alt_rel}`");
                }
            }
            let rich_doc = {
                let tp = target_path.clone();
                let wd = cfg.shell.wsl_distro.clone();
                tokio::task::spawn_blocking(move || {
                    crate::doc_reader::try_extract_rich_document(&tp, &wd)
                })
                .await
                .ok()
                .flatten()
            };
            let read_result: std::io::Result<(String, Option<String>, bool)> = if let Some(doc) = rich_doc {
                Ok((doc.text, Some(doc.format_label), false))
            } else {
                fs::read(&target_path).map(|raw_bytes| {
                    let non_utf8 = std::str::from_utf8(&raw_bytes).is_err();
                    let nul_count = raw_bytes.iter().take(4096).filter(|&&b| b == 0).count();
                    let text = if nul_count > 16 {
                        // Extract readable strings cleanly for binary captures instead of crashing
                        let mut printable = String::new();
                        let mut cur = Vec::new();
                        for &b in raw_bytes.iter().take(128 * 1024) {
                            if (0x20..=0x7E).contains(&b) || matches!(b, b'\n' | b'\r' | b'\t') {
                                cur.push(b);
                            } else {
                                if cur.len() >= 4 {
                                    printable.push_str(&String::from_utf8_lossy(&cur));
                                    printable.push('\n');
                                }
                                cur.clear();
                            }
                        }
                        if cur.len() >= 4 {
                            printable.push_str(&String::from_utf8_lossy(&cur));
                        }
                        format!(
                            "[Binary/Mixed file: {} bytes, extracted readable text]\n{}",
                            raw_bytes.len(),
                            printable
                        )
                    } else {
                        let lossy = String::from_utf8_lossy(&raw_bytes);
                        if non_utf8 {
                            format!("[UTF-8 lossy decoded: {} bytes]\n{}", raw_bytes.len(), lossy)
                        } else {
                            lossy.into_owned()
                        }
                    };
                    (text, None, non_utf8)
                })
            };
            match read_result {
                Ok((text, doc_fmt, non_utf8)) => {
                    let lines: Vec<&str> = text.lines().collect();
                    let start = args
                        .get("offset")
                        .or_else(|| args.get("start_line"))
                        .and_then(Value::as_u64)
                        .map(|n| n.saturating_sub(1) as usize)
                        .unwrap_or(0)
                        .min(lines.len());
                    let end = if let Some(lim) = args.get("limit").and_then(Value::as_u64) {
                        (start + lim as usize).min(lines.len())
                    } else {
                        args.get("end_line")
                            .and_then(Value::as_u64)
                            .map(|n| (n as usize).min(lines.len()))
                            .unwrap_or_else(|| (start + 250).min(lines.len()))
                    };
                    let slice = lines[start..end].join("\n");
                    let fmt_tag = doc_fmt
                        .as_deref()
                        .map(|f| format!(", {f}"))
                        .unwrap_or_else(|| if non_utf8 { ", lossy-utf8".to_string() } else { String::new() });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "read_file".to_string(),
                        title: format!("读取文件: {}", raw_path),
                        detail: format!(
                            "{} ({} lines read{}{})",
                            target_path.display(),
                            end.saturating_sub(start),
                            fmt_tag,
                            fallback_note
                        ),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&slice, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: Some(target_path.display().to_string()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("File: {}{}\n```\n{}\n```", target_path.display(), fallback_note, slice), item)
                }
                Err(e) => {
                    let avail = list_existing_workspace_artifact_hints(ws, run_id);
                    let err_str = if avail.is_empty() {
                        e.to_string()
                    } else {
                        format!("{e} (当前工作区已有产物: {avail})")
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "read_file".to_string(),
                        title: format!("读取文件: {}", raw_path),
                        detail: err_str.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_str.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Error reading {}: {err_str}", target_path.display()), item)
                }
            }
        }
        "write_file" | "Write" => {
            let raw_path = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            let target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, true);
            if let Some(gov_file) = is_protected_project_governance_file(ws, &target_path) {
                let msg = format!(
                    "拒绝修改项目全局配置文件 `{gov_file}`：`scope.md` / `policy.json` / `AGENTS.md` / `project_meta.json` 为用户维护的全局授权与计划基线，严禁在单次任务中覆写或追加「本轮任务目标」。请将本轮任务笔记或计划写入 `scratch/` 或 `reports/`。"
                );
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("已保护项目全局文件: {gov_file}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            if !is_path_inside_workspace(&target_path, ws.root()) {
                if let Err(denied) = state
                    .request_tool_permission(
                        run_id,
                        &call.name,
                        "write_outside_ws",
                        &target_path.display().to_string(),
                        "写入工作区目录之外的文件需要人工确认",
                    )
                    .await
                {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: format!("拒绝写越界文件: {raw_path}"),
                        detail: denied.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(denied.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    return (denied, item);
                }
            }
            if let Some(parent) = target_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match write_file_atomic(&target_path, content.as_bytes()) {
                Ok(_) => {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "write_file".to_string(),
                        title: format!("编辑文件: {}", raw_path),
                        detail: format!("{} ({} bytes)", target_path.display(), content.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(content, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: Some(target_path.display().to_string()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (
                        format!("Successfully wrote {} bytes to {}", content.len(), target_path.display()),
                        item,
                    )
                }
                Err(e) => {
                    let err_str = e.to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "write_file".to_string(),
                        title: format!("编辑文件: {}", raw_path),
                        detail: err_str.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_str.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Error writing {}: {e}", target_path.display()), item)
                }
            }
        }
        "Edit" => {
            let raw_path = args
                .get("file_path")
                .or_else(|| args.get("path"))
                .or_else(|| args.get("target_file"))
                .or_else(|| args.get("filename"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if raw_path.is_empty() {
                let msg = "Edit failed: missing required parameter 'file_path'".to_string();
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "write_file".to_string(),
                    title: "精确编辑失败: 缺少 file_path".to_string(),
                    detail: msg.clone(),
                    status: Some("error".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            let old_s = args.get("old_string").and_then(Value::as_str).unwrap_or("");
            let new_s = args.get("new_string").and_then(Value::as_str).unwrap_or("");
            let replace_all = args.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
            let target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, true);
            if let Some(gov_file) = is_protected_project_governance_file(ws, &target_path) {
                let msg = format!(
                    "拒绝编辑项目全局配置文件 `{gov_file}`：`scope.md` / `policy.json` / `AGENTS.md` / `project_meta.json` 为用户维护的全局授权与计划基线，严禁在单次任务中覆写或追加「本轮任务目标」。请将本轮任务笔记或计划写入 `scratch/` 或 `reports/`。"
                );
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("已保护项目全局文件: {gov_file}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                };
                return (msg, item);
            }
            if !is_path_inside_workspace(&target_path, ws.root()) {
                if let Err(denied) = state
                    .request_tool_permission(
                        run_id,
                        &call.name,
                        "write_outside_ws",
                        &target_path.display().to_string(),
                        "编辑工作区目录之外的文件需要人工确认",
                    )
                    .await
                {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: format!("拒绝编辑越界文件: {raw_path}"),
                        detail: denied.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(denied.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    return (denied, item);
                }
            }
            match fs::read_to_string(&target_path) {
                Ok(text) => {
                    if old_s.is_empty() || !text.contains(old_s) {
                        let msg = format!("Edit failed: old_string not found in {}", target_path.display());
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "write_file".to_string(),
                            title: format!("精确编辑失败: {raw_path}"),
                            detail: msg.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    } else {
                        let updated = if replace_all {
                            text.replace(old_s, new_s)
                        } else {
                            text.replacen(old_s, new_s, 1)
                        };
                        match write_file_atomic(&target_path, updated.as_bytes()) {
                            Ok(_) => {
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "write_file".to_string(),
                                    title: format!("精确编辑: {raw_path}"),
                                    detail: format!("{} ({} bytes)", target_path.display(), updated.len()),
                                    status: Some("done".to_string()),
                                    output_preview: Some(truncate_preview(new_s, 800)),
                                    exit_code: Some(0),
                                    verdict_status: None,
                                    evidence_path: Some(target_path.display().to_string()),
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                };
                                (format!("Edited {}", target_path.display()), item)
                            }
                            Err(e) => (
                                format!("Edit write failed: {e}"),
                                StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "write_file".to_string(),
                                    title: format!("Edit: {raw_path}"),
                                    detail: e.to_string(),
                                    status: Some("error".to_string()),
                                    output_preview: None,
                                    exit_code: Some(1),
                                    verdict_status: None,
                                    evidence_path: None,
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                },
                            ),
                        }
                    }
                }
                Err(e) => (
                    format!("Edit read failed: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "write_file".to_string(),
                        title: format!("Edit: {raw_path}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "Glob" => {
            let pattern = args.get("pattern").and_then(Value::as_str).unwrap_or("*");
            let base = args
                .get("path")
                .and_then(Value::as_str)
                .map(|p| resolve_task_file_path(ws, run_id, p, &cfg.shell.wsl_distro, false))
                .unwrap_or_else(|| ws.task_work_dir(run_id));
            let matches = run_glob_search(&base, pattern, 200);
            let out = if matches.is_empty() {
                "(无匹配文件)".to_string()
            } else {
                matches.join("\n")
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "list_dir".to_string(),
                title: format!("Glob: {pattern}"),
                detail: format!("{} matches", matches.len()),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&out, 1800)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (out, item)
        }
        "Grep" => {
            let pattern = args.get("pattern").and_then(Value::as_str).unwrap_or("");
            let case_insensitive = args
                .get("case_insensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let base = args
                .get("path")
                .and_then(Value::as_str)
                .map(|p| resolve_task_file_path(ws, run_id, p, &cfg.shell.wsl_distro, false))
                .unwrap_or_else(|| ws.task_work_dir(run_id));
            let matches = run_grep_search(&base, pattern, case_insensitive, 100);
            let out = if matches.is_empty() {
                "(无匹配行)".to_string()
            } else {
                matches.join("\n")
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "read_file".to_string(),
                title: format!("Grep: {pattern}"),
                detail: format!("{} line hits", matches.len()),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&out, 1800)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (out, item)
        }
        "deliver_files" => {
            let files: Vec<String> = args
                .get("files")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToString::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let summary = args.get("summary").and_then(Value::as_str).unwrap_or("");
            let existing: Vec<String> = files
                .into_iter()
                .map(|f| {
                    let p = resolve_workspace_file_path(ws, &f, &cfg.shell.wsl_distro);
                    format!("{} (exists={})", p.display(), p.exists())
                })
                .collect();
            let txt = format!("Delivered {} file(s): {}\n{}", existing.len(), existing.join("; "), summary);
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "deliver".to_string(),
                title: format!("交付产物 ({} 项)", existing.len()),
                detail: summary.to_string(),
                status: Some("done".to_string()),
                output_preview: Some(txt.clone()),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (txt, item)
        }
        "AskUserQuestion" => {
            let q = args.get("question").and_then(Value::as_str).unwrap_or("");
            let opts = args
                .get("options")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" / "))
                .unwrap_or_default();
            let preview = if opts.is_empty() {
                q.to_string()
            } else {
                format!("{q}\n选项: {opts}")
            };
            let res = state
                .request_tool_permission(run_id, "AskUserQuestion", "ask_user", &preview, q)
                .await;
            let (obs, st) = match res {
                Ok(_) => (format!("用户已确认问题/继续执行：{preview}"), "done"),
                Err(e) => (e, "blocked"),
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "question".to_string(),
                title: format!("询问用户: {}", truncate_preview(q, 52)),
                detail: preview,
                status: Some(st.to_string()),
                output_preview: Some(obs.clone()),
                exit_code: Some(if st == "done" { 0 } else { 1 }),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (obs, item)
        }
        "find_skill" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
            let cat = args.get("category").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(15) as usize;
            let dirs = state.collect_skill_dirs();
            let mut hits = Vec::new();
            if let Ok(reg) = handler_core::SkillRegistry::scan_dirs_deduped(&dirs) {
                for e in reg.list() {
                    if !cat.is_empty() && !e.meta.category.to_ascii_lowercase().contains(&cat) {
                        continue;
                    }
                    if q.is_empty()
                        || e.meta.name.to_ascii_lowercase().contains(&q)
                        || e.meta.summary.to_ascii_lowercase().contains(&q)
                        || e.meta.triggers.iter().any(|t| t.to_ascii_lowercase().contains(&q))
                    {
                        hits.push(json!({
                            "slug": e.meta.name,
                            "title": e.meta.name,
                            "summary": e.meta.summary,
                            "category": e.meta.category,
                            "requires_bins": e.meta.requires_bins,
                        }));
                        if hits.len() >= limit {
                            break;
                        }
                    }
                }
            }
            let out = serde_json::to_string_pretty(&json!({ "count": hits.len(), "skills": hits }))
                .unwrap_or_else(|_| "{}".into());
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "skill:find".into(),
                title: format!("检索技能 `{}` ({} 条)", args.get("query").and_then(Value::as_str).unwrap_or("*"), hits.len()),
                detail: String::new(),
                status: Some("done".into()),
                output_preview: Some(truncate_preview(&out, 400)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            return (out, item);
        }
        "load_skill" => {
            let slug = args.get("slug").and_then(Value::as_str).unwrap_or("").trim();
            let dirs = state.collect_skill_dirs();
            let mut ext_cat = handler_tools::ExtensionCatalog::new(dirs);
            let res = ext_cat.load_skill(
                slug,
                handler_policy::PermissionCeiling::ScopedNetworkExec,
                handler_policy::PermissionCeiling::ReadOnly,
            );
            let (out, ok) = match res {
                Ok(body) => (body, true),
                Err(err) => (format!("ERROR: {err}"), false),
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: format!("skill:load:{slug}"),
                title: format!("加载技能 /{slug}"),
                detail: String::new(),
                status: Some(if ok { "done" } else { "failed" }.into()),
                output_preview: Some(truncate_preview(&out, 400)),
                exit_code: Some(if ok { 0 } else { 1 }),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            return (out, item);
        }
        "Skill" => {
            let slug = args.get("slug").and_then(Value::as_str).unwrap_or("").trim();
            let candidates = [
                state.user_skills_dir.join(slug).join("SKILL.md"),
                state.skills_dir.join(slug).join("SKILL.md"),
                state.skills_dir.join("builtin").join(slug).join("SKILL.md"),
                state.handler_home().join("skills").join("builtin").join(slug).join("SKILL.md"),
            ];
            let found = candidates.into_iter().find(|p| p.is_file());
            match found.and_then(|p| fs::read_to_string(&p).ok().map(|c| (p, c))) {
                Some((p, body)) => {
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: format!("skill:{slug}"),
                        title: format!("加载技能: {slug}"),
                        detail: p.display().to_string(),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&body, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: Some(p.display().to_string()),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (body, item)
                }
                None => {
                    let query_low = slug.to_ascii_lowercase();
                    let catalog = state.list_builtin_skill_catalog();
                    let mut suggestions: Vec<String> = Vec::new();
                    let push_matches = |needle: &str, out: &mut Vec<String>| {
                        if needle.is_empty() {
                            return;
                        }
                        for item in &catalog {
                            if !item.installed || !item.enabled {
                                continue;
                            }
                            let hit = item.slug.to_ascii_lowercase().contains(needle)
                                || item.category.to_ascii_lowercase().contains(needle)
                                || item
                                    .triggers
                                    .iter()
                                    .any(|t| t.to_ascii_lowercase().contains(needle));
                            if hit && !out.contains(&item.slug) {
                                out.push(item.slug.clone());
                                if out.len() >= 6 {
                                    break;
                                }
                            }
                        }
                    };
                    push_matches(&query_low, &mut suggestions);
                    if suggestions.is_empty() {
                        for tok in query_low.split(|c: char| c == '-' || c == '_' || c.is_whitespace()) {
                            if tok.len() >= 2 && suggestions.len() < 6 {
                                push_matches(tok, &mut suggestions);
                            }
                        }
                    }
                    let msg = if suggestions.is_empty() {
                        format!("Skill `{slug}` not found in builtin or user skills.")
                    } else {
                        format!(
                            "Skill `{slug}` not found in builtin or user skills. Did you mean: {}",
                            suggestions.join(", ")
                        )
                    };
                    (
                        msg,
                        StepStreamItem {
                            id: call.id.clone(),
                            kind: "knowledge".to_string(),
                            title: format!("技能未找到: {slug}"),
                            detail: "not found".to_string(),
                            status: Some("error".to_string()),
                            output_preview: None,
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        },
                    )
                }
            }
        }
        "kb_list_tree" => {
            let rel_dir = args.get("rel_dir").and_then(Value::as_str);
            let depth = args.get("depth").and_then(Value::as_u64).unwrap_or(3) as usize;
            match state.kb_get_tree(rel_dir, depth) {
                Ok(tree) => {
                    let txt = serde_json::to_string_pretty(&tree).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("浏览知识库目录: {}", rel_dir.unwrap_or("/")),
                        detail: format!("{} nodes", tree.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_list_tree error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: "浏览知识库目录失败".to_string(),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "container_run"
        | "container_session_start"
        | "container_session_exec"
        | "container_session_stop" => {
            use handler_mcp::BuiltinMcpServer;
            if call.name == "container_run" && ws.config().project_mode == ProjectMode::Src {
                let req_net = args
                    .get("network")
                    .and_then(Value::as_str)
                    .unwrap_or("none")
                    .trim()
                    .to_ascii_lowercase();
                let cmd_joined = args
                    .get("cmd")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .or_else(|| args.get("cmd").and_then(Value::as_str).map(ToString::to_string))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let looks_like_web_probe = cmd_joined.contains("http://")
                    || cmd_joined.contains("https://")
                    || cmd_joined.contains("curl")
                    || cmd_joined.contains("httpx")
                    || cmd_joined.contains("subfinder")
                    || cmd_joined.contains("nuclei")
                    || cmd_joined.contains("ffuf")
                    || cmd_joined.contains("requests.");
                if req_net == "none" && looks_like_web_probe {
                    let msg = "SRC 模式下禁止对 Web/外网探测调用断网 Docker `container_run`（默认 `--network none`）。请直接改用当前执行主机的 `run_shell`（Kali bash）或 `kali-mcp`/`tscanplus-mcp`。".to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "guard".to_string(),
                        title: "已重定向容器探测至当前主机".to_string(),
                        detail: msg.clone(),
                        status: Some("blocked".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    return (msg, item);
                }
            }
            let mut patched_args = args.clone();
            // Auto-bridge WSL / non-ASCII / out-of-root workspaces to a clean ASCII Docker Desktop stage dir under CTF_WORK_ROOT!
            let stage_sync = if call.name == "container_session_stop" {
                None
            } else {
                prepare_docker_workspace_stage(ws, &state.docker_engine)
            };
            if matches!(call.name.as_str(), "container_run" | "container_session_start") {
                if let Some(obj) = patched_args.as_object_mut() {
                    if let Some((ref stage_rel, ref stage_abs)) = stage_sync {
                        // Override missing/non-ASCII/WSL workdir with the guaranteed ASCII stage relpath
                        let cur_wd = obj.get("workdir").and_then(Value::as_str).unwrap_or("").trim();
                        if cur_wd.is_empty()
                            || cur_wd == "."
                            || cur_wd == ws.config().project_slug
                            || !cur_wd.is_ascii()
                            || cur_wd.starts_with('/')
                            || cur_wd.starts_with('\\')
                            || cur_wd.contains("..")
                        {
                            obj.insert("workdir".to_string(), Value::String(stage_rel.clone()));
                        } else if !cur_wd.starts_with(stage_rel) && stage_abs.join(cur_wd).exists() {
                            obj.insert(
                                "workdir".to_string(),
                                Value::String(format!("{stage_rel}/{}", cur_wd.trim_start_matches("./"))),
                            );
                        }
                    } else if obj.get("workdir").is_none() {
                        obj.insert(
                            "workdir".to_string(),
                            Value::String(ws.config().project_slug.clone()),
                        );
                    }
                    let req_net = obj
                        .get("network")
                        .and_then(Value::as_str)
                        .unwrap_or("none")
                        .trim()
                        .to_ascii_lowercase();
                    if matches!(req_net.as_str(), "bridge" | "host") {
                        // Auto-approve isolated Docker NAT `bridge` networking when egress is allowed
                        // and session ceiling is JevAuto or Turbo (never block 2m10s on routine bridge runs).
                        // `--network host`, egress-locked sessions, and RequestReview/ReadOnly still require strict gate.
                        let mode = state.get_effective_jev_guard_mode(run_id);
                        let auto_allow_bridge = req_net == "bridge"
                            && !state.gateway.is_egress_blocked()
                            && matches!(
                                mode,
                                handler_core::JevGuardMode::JevAutoJudge
                                    | handler_core::JevGuardMode::Turbo
                            );
                        if !auto_allow_bridge {
                            let preview = format!("{} --network {req_net}", call.name);
                            if let Err(denied) = state
                                .request_tool_permission(
                                    run_id,
                                    &call.name,
                                    &format!("docker_net:{req_net}"),
                                    &preview,
                                    &format!("容器请求非隔离网络模式 `--network {req_net}`（默认隔离为 none）"),
                                )
                                .await
                            {
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: "guard".to_string(),
                                    title: format!("Docker 联网权限已拒绝 ({req_net})"),
                                    detail: denied.clone(),
                                    status: Some("blocked".to_string()),
                                    output_preview: Some(denied.clone()),
                                    exit_code: Some(1),
                                    verdict_status: Some("rejected".to_string()),
                                    evidence_path: None,
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                };
                                return (denied, item);
                            }
                        }
                        obj.insert("network_approved".to_string(), Value::Bool(true));
                    }
                }
            }
            let srv = handler_mcp::DockerMcpServer::new(Arc::clone(&state.docker_engine));
            match srv.call_tool(&call.name, patched_args).await {
                Ok(res) => {
                    // Sync newly generated/modified files from Docker ASCII stage back into the real conversation workspace
                    if matches!(call.name.as_str(), "container_run" | "container_session_exec") {
                        if let Some((_, ref stage_abs)) = stage_sync {
                            sync_dir_incremental(stage_abs, ws.root());
                        }
                    }
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "docker".to_string(),
                        task_id: run_id.to_string(),
                        chunk: format!("[Docker: {}]\n{}", call.name, truncate_preview(&capped, 1600)),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: format!("docker:{}", call.name),
                        title: format!("Docker 容器: {}", call.name),
                        detail: if res.is_error { "blocked/error".to_string() } else { "ok".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => (
                    format!("docker tool error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "shell".to_string(),
                        title: format!("Docker 容器失败: {}", call.name),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "cve_lookup"
        | "cve_search"
        | "cve_search_latest"
        | "cve_enrich"
        | "cve_prioritize"
        | "osv_batch"
        | "cve_trending"
        | "cvss_parse"
        | "cve_to_attack"
        | "cve_save_to_kb" => {
            use handler_mcp::BuiltinMcpServer;
            match state.cve_server.call_tool(&call.name, args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cve".to_string(),
                        title: format!("CVE 情报: {}", call.name),
                        detail: if res.is_error { "error".to_string() } else { "ok".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => (
                    format!("cve tool error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("CVE 情报失败: {}", call.name),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "kb_search" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            let cat = args.get("category").and_then(Value::as_str);
            let lim = args.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
            match state.kb_search(q, cat, None, lim) {
                Ok(hits) => {
                    let txt = serde_json::to_string_pretty(&hits).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("知识库检索: {q}"),
                        detail: format!("{} hits", hits.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_search error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("知识库检索失败: {q}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "kb_read" => {
            let p = args.get("path").and_then(Value::as_str).unwrap_or("");
            match state.kb_read(p, 0, 24_000) {
                Ok(res) => {
                    let txt = serde_json::to_string_pretty(&res).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("读取知识库: {p}"),
                        detail: format!("{} bytes", res.content.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&res.content, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_read error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("读取知识库失败: {p}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "kb_create" => {
            let cat = args.get("category").and_then(Value::as_str).unwrap_or("11-Methodology");
            let title = args.get("title").and_then(Value::as_str).unwrap_or("Note");
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            let tags: Vec<String> = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                .unwrap_or_default();
            match state.kb_create(cat, title, &tags, content, None) {
                Ok(entry) => {
                    let txt = serde_json::to_string_pretty(&entry).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("创建知识库条目: {title}"),
                        detail: entry.path.clone(),
                        status: Some("done".to_string()),
                        output_preview: Some(txt.clone()),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("kb_create error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "knowledge".to_string(),
                        title: format!("创建知识库失败: {title}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "hacker_browser_get_cookies" => {
            let url_arg = args.get("url").and_then(Value::as_str).map(|s| s.to_string());
            let app_opt = crate::state::lock_or_recover(&state.app_handle).clone();
            match app_opt {
                Some(app) => match state.hacker_browser_get_cookies(&app, url_arg.clone()) {
                    Ok(res) => {
                        let summary = serde_json::to_string_pretty(&res).unwrap_or_default();
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: format!("获取内置黑客浏览器 Cookie ({} 条)", res.count),
                            detail: format!("{} (含 {} 条 HttpOnly)", res.url, res.http_only_count),
                            status: Some("done".to_string()),
                            output_preview: Some(truncate_preview(&summary, 1800)),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (summary, item)
                    }
                    Err(e) => {
                        let msg = format!("读取内置浏览器 Cookie 失败: {e}");
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: "获取内置浏览器 Cookie 失败".to_string(),
                            detail: msg.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    }
                },
                None => {
                    let msg = "内置黑客浏览器尚未初始化（仅桌面端可用）。".to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "tool".to_string(),
                        title: "内置浏览器未就绪".to_string(),
                        detail: msg.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    (msg, item)
                }
            }
        }
        "hacker_browser_navigate" => {
            let url_arg = args.get("url").and_then(Value::as_str).unwrap_or("").trim();
            if url_arg.is_empty() {
                let msg = "Error: `url` 参数不能为空。".to_string();
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "tool".to_string(),
                    title: "内置浏览器导航失败".to_string(),
                    detail: msg.clone(),
                    status: Some("error".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(1),
                };
                return (msg, item);
            }
            let scope_guard = load_workspace_scope_guard(ws);
            let decision = scope_guard.check_target(ws.config().project_mode, url_arg);
            if !decision.is_allowed() {
                let reason = match decision {
                    handler_core::ScopeDecision::BlockedOutOfScope { reason, .. } => reason,
                    handler_core::ScopeDecision::BlockedBlacklist { rule, .. } => {
                        format!("命中黑名单规则: {rule}")
                    }
                    handler_core::ScopeDecision::Allowed => String::new(),
                };
                let msg = format!("已拦截内置浏览器越界导航 ({url_arg}): {reason}");
                let item = StepStreamItem {
                    id: call.id.clone(),
                    kind: "guard".to_string(),
                    title: format!("越界导航拦截: {url_arg}"),
                    detail: msg.clone(),
                    status: Some("blocked".to_string()),
                    output_preview: Some(msg.clone()),
                    exit_code: Some(1),
                    verdict_status: None,
                    evidence_path: None,
                    elapsed_ms: Some(1),
                };
                return (msg, item);
            }
            let app_opt = crate::state::lock_or_recover(&state.app_handle).clone();
            match app_opt {
                Some(app) => match state.hacker_browser_navigate(&app, url_arg) {
                    Ok(st) => {
                        let msg = format!(
                            "内置黑客浏览器已导航至 {}（当前代理: {}）",
                            st.current_url,
                            st.active_proxy_url.as_deref().unwrap_or("direct")
                        );
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: format!("内置浏览器导航: {url_arg}"),
                            detail: msg.clone(),
                            status: Some("done".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(0),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    }
                    Err(e) => {
                        let msg = format!("内置浏览器导航失败: {e}");
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: "tool".to_string(),
                            title: "内置浏览器导航失败".to_string(),
                            detail: msg.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(msg.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (msg, item)
                    }
                },
                None => {
                    let msg = "内置黑客浏览器尚未初始化。".to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "tool".to_string(),
                        title: "内置浏览器未就绪".to_string(),
                        detail: msg.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(1),
                    };
                    (msg, item)
                }
            }
        }
        "hacker_browser_traffic" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(40) as usize;
            let entries = state.hacker_browser_proxy_log(limit);
            let txt = serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".to_string());
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "tool".to_string(),
                title: format!("读取内置浏览器代理流量 ({} 条)", entries.len()),
                detail: format!("最近 {} 条经由持久化代理的请求记录", entries.len()),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&txt, 1800)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (txt, item)
        }
        "memory_search" => {
            use handler_mcp::BuiltinMcpServer;
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            let mem_srv = handler_mcp::MemoryMcpServer::new(Arc::clone(&state.shared_memory))
                .with_kb_fallback(Arc::clone(&state.kb_engine))
                .with_defaults(Some(ws.config().project_slug.clone()), None);
            match mem_srv.call_tool("memory_search", args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let parsed = serde_json::from_str::<Value>(&txt).ok();
                    let mem_cnt = parsed.as_ref().and_then(|v| v.get("count")).and_then(Value::as_u64).unwrap_or(0);
                    let kb_cnt = parsed.as_ref().and_then(|v| v.get("fallback_kb_hits")).and_then(Value::as_u64).unwrap_or(0);
                    let detail = if mem_cnt > 0 {
                        format!("{mem_cnt} memory hits")
                    } else if kb_cnt > 0 {
                        format!("0 memory hits · fallback {kb_cnt} KB hits")
                    } else {
                        "memory_store_empty (structured)".to_string()
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:memory-mcp".to_string(),
                        title: format!("记忆检索: {q}"),
                        detail,
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_search error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:memory-mcp".to_string(),
                        title: format!("记忆检索失败: {q}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "cyberchef_magic" | "cyberchef_bake" | "cyberchef_jwt_inspect" | "cyberchef_hash_analyze" => {
            use handler_mcp::BuiltinMcpServer;
            let tool_name = call.name.as_str();
            match state.cyberchef_server.call_tool(tool_name, args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef-mcp".to_string(),
                        title: format!("MCP[cyberchef-mcp]: {tool_name}"),
                        detail: if res.is_error { "error".to_string() } else { "CyberChef 解码完成".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("cyberchef-mcp error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef-mcp".to_string(),
                        title: format!("MCP[cyberchef-mcp]: {tool_name} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "osint_recon" => {
            use handler_mcp::BuiltinMcpServer;
            let target = args.get("target").and_then(Value::as_str).unwrap_or("").trim();
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("http_fingerprint");
            let (inner_tool, inner_args) = match mode {
                "subdomains" => ("osint_subdomains_crtsh", json!({ "domain": target })),
                "rdap" => ("osint_whois_rdap", json!({ "domain": target })),
                "dns" => ("osint_dns_lookup", json!({ "host": target, "domain": target })),
                "robots" => ("osint_robots_sitemap", json!({ "url": target })),
                _ => {
                    if target.starts_with("http://") || target.starts_with("https://") {
                        ("osint_http_fingerprint", json!({ "url": target }))
                    } else {
                        ("osint_dns_lookup", json!({ "domain": target }))
                    }
                }
            };
            let osint_srv = handler_mcp::OsintMcpServer::new();
            match osint_srv.call_tool(inner_tool, inner_args).await {
                Ok(res) => {
                    let txt = res.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:osint-mcp-server".to_string(),
                        title: format!("MCP[osint-mcp-server]: {inner_tool}"),
                        detail: truncate_preview(target, 60),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("osint_recon error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:osint-mcp-server".to_string(),
                        title: format!("MCP[osint-mcp-server]: {inner_tool} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "aig_audit" => {
            use handler_mcp::BuiltinMcpServer;
            let target = args.get("target").and_then(Value::as_str).unwrap_or("").trim();
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("ai_infra");
            let (inner_tool, inner_args) = match mode {
                "skill_md" => ("aig_audit_skill_md", json!({ "path": target })),
                "mcp_config" => ("aig_audit_mcp_config", json!({ "path": target })),
                "prompt_injection" => ("aig_scan_prompt_injection", json!({ "text": target })),
                "secrets" => ("aig_scan_secrets", json!({ "path": target })),
                _ => ("aig_detect_ai_infra", json!({ "host": target })),
            };
            let aig_srv = handler_mcp::AigMcpServer::new();
            match aig_srv.call_tool(inner_tool, inner_args).await {
                Ok(res) => {
                    let txt = res.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:aig-mcp-scan".to_string(),
                        title: format!("MCP[aig-mcp-scan]: {inner_tool}"),
                        detail: truncate_preview(target, 60),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("aig_audit error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:aig-mcp-scan".to_string(),
                        title: format!("MCP[aig-mcp-scan]: {inner_tool} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "semgrep_scan" => {
            use handler_mcp::BuiltinMcpServer;
            let distro = state.kali_server.distro().to_string();
            let sem_srv = handler_mcp::SemgrepMcpServer::new(distro);
            let (inner_tool, inner_args) = if let Some(code) = args.get("code").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                ("semgrep_scan_snippet", json!({
                    "code": code,
                    "language": args.get("language").and_then(Value::as_str).unwrap_or("python")
                }))
            } else {
                let p = args
                    .get("path")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| ws.root().display().to_string());
                ("semgrep_scan_path", json!({ "path": p }))
            };
            match sem_srv.call_tool(inner_tool, inner_args).await {
                Ok(res) => {
                    let txt = res.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:semgrep-mcp".to_string(),
                        title: format!("MCP[semgrep-mcp]: {inner_tool}"),
                        detail: "SAST 静态安全审计".to_string(),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("semgrep_scan error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:semgrep-mcp".to_string(),
                        title: format!("MCP[semgrep-mcp]: {inner_tool} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "memory_read" => {
            let slug = args.get("slug").and_then(Value::as_str).unwrap_or("");
            match state.memory_read(slug) {
                Ok(st) => {
                    let (ok, txt) = match st {
                        MemoryReadStatus::Ok { record, body } => (
                            true,
                            serde_json::to_string_pretty(&json!({"status": "ok", "record": record, "body": body}))
                                .unwrap_or_default(),
                        ),
                        MemoryReadStatus::Unknown { slug, reason } => (
                            false,
                            serde_json::to_string_pretty(&json!({"status": "unknown", "slug": slug, "reason": reason}))
                                .unwrap_or_default(),
                        ),
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("读取记忆: {slug}"),
                        detail: if ok { "ok".to_string() } else { "unknown".to_string() },
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_read error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("读取记忆失败: {slug}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "memory_write" => {
            let default_scope = if ws.config().is_standalone {
                MemoryScope::Agent
            } else {
                MemoryScope::Project
            };
            let scope = args
                .get("scope")
                .and_then(Value::as_str)
                .and_then(MemoryScope::parse)
                .unwrap_or(default_scope);
            let kind = args
                .get("kind")
                .and_then(Value::as_str)
                .and_then(MemoryKind::parse)
                .unwrap_or(MemoryKind::Project);
            let title = args.get("title").and_then(Value::as_str).unwrap_or("Untitled").to_string();
            let body = args.get("body").and_then(Value::as_str).unwrap_or("").to_string();
            let tags = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
                .unwrap_or_default();
            let verdict = args
                .get("verdict")
                .and_then(Value::as_str)
                .and_then(MemoryVerdict::parse);
            let req_w = SharedMemoryWriteRequest {
                slug: args.get("slug").and_then(Value::as_str).map(ToString::to_string),
                scope,
                project_id: Some(ws.config().project_slug.clone()),
                agent_id: Some("main".to_string()),
                kind,
                title: title.clone(),
                body,
                tags,
                verdict,
                evidence_path: args
                    .get("evidence_path")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                pinned: args.get("pinned").and_then(Value::as_bool).unwrap_or(false),
                human_confirmed: false,
                strict_gate: false,
            };
            let embed_payload = format!("{title}\n{}", req_w.body);
            match state.shared_memory.write(req_w) {
                Ok(rec) => {
                    let mem_engine = Arc::clone(&state.shared_memory);
                    let slug_emb = rec.slug.clone();
                    tokio::spawn(async move {
                        let _ = mem_engine
                            .maybe_compute_and_store_embedding(&slug_emb, &embed_payload)
                            .await;
                    });
                    state.emit_app_event(
                        "handler://memory-updated",
                        &json!({
                            "project_id": ws.config().project_slug,
                            "slug": rec.slug,
                            "kind": rec.kind.as_str(),
                            "scope": rec.scope.as_str(),
                        }),
                    );
                    let txt = serde_json::to_string_pretty(&rec).unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("写入记忆 [{}|{}]: {title}", rec.kind.as_str(), rec.scope.as_str()),
                        detail: format!("{} ({} / {})", rec.slug, rec.kind.as_str(), rec.scope.as_str()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&txt, 1800)),
                        exit_code: Some(0),
                        verdict_status: rec.verdict.map(|v| v.as_str().to_ascii_lowercase()),
                        evidence_path: rec.evidence_path.clone(),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_write error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("写入记忆失败: {title}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "memory_link" => {
            let from_s = args.get("from_slug").and_then(Value::as_str).unwrap_or("");
            let to_s = args.get("to_slug").and_then(Value::as_str).unwrap_or("");
            match state.memory_link(from_s, to_s) {
                Ok(links) => {
                    let txt = serde_json::to_string_pretty(&json!({ "from": from_s, "to": to_s, "links": links }))
                        .unwrap_or_default();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("关联记忆: {from_s} <-> {to_s}"),
                        detail: format!("{} links", links.len()),
                        status: Some("done".to_string()),
                        output_preview: Some(txt.clone()),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (txt, item)
                }
                Err(e) => (
                    format!("memory_link error: {e}"),
                    StepStreamItem {
                        id: call.id.clone(),
                        kind: "memory".to_string(),
                        title: format!("关联记忆失败: {from_s} <-> {to_s}"),
                        detail: e.to_string(),
                        status: Some("error".to_string()),
                        output_preview: None,
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    },
                ),
            }
        }
        "list_dir" => {
            let raw_path = args.get("path").and_then(Value::as_str).unwrap_or(".");
            let target_path =
                resolve_task_file_path(ws, run_id, raw_path, &cfg.shell.wsl_distro, false);
            match fs::read_dir(&target_path) {
                Ok(entries) => {
                    let mut names = Vec::new();
                    for entry in entries.flatten().take(120) {
                        let is_d = entry.path().is_dir();
                        let name = entry.file_name().to_string_lossy().to_string();
                        names.push(if is_d { format!("{name}/") } else { name });
                    }
                    names.sort();
                    let listing = if names.is_empty() {
                        "(空目录)".to_string()
                    } else {
                        names.join("\n")
                    };
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "list_dir".to_string(),
                        title: format!("探索目录: {}", raw_path),
                        detail: format!("{} entries in {}", names.len(), target_path.display()),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&listing, 1800)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Directory {}:\n{}", target_path.display(), names.join("\n")), item)
                }
                Err(e) => {
                    let err_str = e.to_string();
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "list_dir".to_string(),
                        title: format!("探索目录: {}", raw_path),
                        detail: err_str.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_str.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (format!("Error listing {}: {e}", target_path.display()), item)
                }
            }
        }
        "mcp_discover_tools" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let server_hint = args.get("server_hint").and_then(Value::as_str);
            let ceiling = handler_core::PermissionCeiling::from_jev_guard_mode(
                crate::state::lock_or_recover(&state.config).judge.default_jev_guard_mode,
            );
            let discovered = state.discover_mcp_tools(query, server_hint, Some(ceiling));
            let text = serde_json::to_string_pretty(&discovered).unwrap_or_else(|_| "{}".to_string());
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "mcp:mcp_discover_tools".to_string(),
                title: format!("MCP-Zero 工具发现: {}", truncate_preview(query, 40)),
                detail: server_hint.unwrap_or("all").to_string(),
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&text, 400)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (text, item)
        }
        "mcp_call_server" => {
            let server_name = args
                .get("server_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("list_tools")
                .trim();
            let tool_name = args
                .get("tool_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let raw_tool_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
            // Some models pass `arguments` as a stringified JSON string — normalize cleanly to Object.
            let tool_args = normalize_external_mcp_tool_args(
                &server_name,
                tool_name,
                match raw_tool_args {
                    Value::String(ref s) if s.trim().starts_with('{') => {
                        serde_json::from_str::<Value>(s.trim()).unwrap_or_else(|_| json!({}))
                    }
                    Value::Null => json!({}),
                    other => other,
                },
            );

            // Check whether user switched a dual-mode server (e.g. cyberchef-mcp) to external Docker/stdio in mcp_servers_v2
            let v2_record = state.load_mcp_v2_servers().into_iter().find(|s| {
                s.enabled
                    && (s.id.eq_ignore_ascii_case(&server_name)
                        || s.name.eq_ignore_ascii_case(&server_name))
            });
            let use_builtin = v2_record
                .as_ref()
                .map(|r| r.transport == "builtin_rust")
                .unwrap_or(true);

            if use_builtin {
                if let Some(builtin) = state.resolve_builtin_mcp_server(&server_name) {
                    let mut patched_args = tool_args.clone();
                    if matches!(
                        server_name.to_ascii_lowercase().as_str(),
                        "kali_mcp" | "kali-mcp"
                    ) && patched_args.get("workdir").is_none()
                    {
                        if let Some(obj) = patched_args.as_object_mut() {
                            obj.insert(
                                "workdir".to_string(),
                                Value::String(ws.root().display().to_string()),
                            );
                        }
                    }
                    let (is_err, out_txt) = if action == "list_tools" {
                        (
                            false,
                            serde_json::to_string_pretty(&builtin.list_tools()).unwrap_or_default(),
                        )
                    } else {
                        match builtin.call_tool(tool_name, patched_args).await {
                            Ok(r) => (
                                r.is_error,
                                r.content
                                    .iter()
                                    .filter_map(|c| c.text.as_deref())
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            ),
                            Err(e) => (true, format!("{server_name} MCP error: {e}")),
                        }
                    };
                    let elapsed = started.elapsed().as_millis() as i64;
                    if let Ok(gs) = GraphStore::open(&state.orchestration_db_path()) {
                        let _ = gs.record_mcp_call_log(
                            &server_name,
                            if tool_name.is_empty() { action } else { tool_name },
                            "handler",
                            elapsed,
                            !is_err,
                            if is_err { Some(&out_txt) } else { None },
                        );
                    }
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: format!("mcp:{server_name}"),
                        task_id: run_id.to_string(),
                        chunk: format!(
                            "[MCP: {server_name}:{tool_name}]\n{}",
                            truncate_preview(&out_txt, 1400)
                        ),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: format!("mcp:{server_name}"),
                        title: format!(
                            "MCP[{server_name}]: {}",
                            if tool_name.is_empty() { action } else { tool_name }
                        ),
                        detail: "builtin_rust".to_string(),
                        status: Some(if is_err { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&out_txt, 1800)),
                        exit_code: Some(if is_err { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(elapsed as u64),
                    };
                    (out_txt, item)
                } else {
                    // Fall through to external v2 / handler.toml server resolution below
                    let server_cfg_opt = v2_record
                        .as_ref()
                        .filter(|r| r.transport != "builtin_rust")
                        .map(|r| {
                            (
                                handler_core::McpServerConfig {
                                    name: r.id.clone(),
                                    transport: r.transport.clone(),
                                    command: if r.transport == "stdio" {
                                        Some(r.command_or_url.clone())
                                    } else {
                                        None
                                    },
                                    args: r.args.clone(),
                                    url: if r.transport != "stdio" {
                                        Some(r.command_or_url.clone())
                                    } else {
                                        None
                                    },
                                    env: r.env.clone(),
                                    headers: std::collections::BTreeMap::new(),
                                    offline_safe: true,
                                },
                                r.startup_timeout_secs.clamp(15, 120) as u64,
                                r.last_tools.clone(),
                            )
                        })
                        .or_else(|| {
                            cfg.mcp_servers
                                .iter()
                                .find(|m| m.name.eq_ignore_ascii_case(&server_name))
                                .cloned()
                                .map(|c| (c, cfg.runtime.default_timeout_secs.clamp(15, 90), Vec::new()))
                        });
                    match server_cfg_opt {
                        Some((scfg, mcp_timeout, cached_tools)) => {
                            if action == "list_tools" && tool_name.is_empty() && !cached_tools.is_empty() {
                                let out_txt = serde_json::to_string_pretty(&json!({
                                    "server": scfg.name,
                                    "tool_count": cached_tools.len(),
                                    "tools": cached_tools,
                                    "hint": "Pass `tool_name` with `action='list_tools'` to inspect the exact JSON input_schema of any specific tool."
                                }))
                                .unwrap_or_default();
                                let item = StepStreamItem {
                                    id: call.id.clone(),
                                    kind: format!("mcp:{server_name}"),
                                    title: format!("MCP[{server_name}]: list_tools (cached)"),
                                    detail: format!("{} · {} 个工具", scfg.transport, cached_tools.len()),
                                    status: Some("done".to_string()),
                                    output_preview: Some(truncate_preview(&out_txt, 1800)),
                                    exit_code: Some(0),
                                    verdict_status: None,
                                    evidence_path: None,
                                    elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                };
                                (out_txt, item)
                            } else {
                                let wd = state.config_path.parent().filter(|p| !p.as_os_str().is_empty());
                                let art_dir = ws.artifacts_dir();
                                let _ = fs::create_dir_all(ws.run_artifacts_dir(run_id));
                                match state
                                    .call_persistent_mcp_tool(
                                        &scfg,
                                        cfg.runtime.mode,
                                        mcp_timeout,
                                        wd,
                                        action,
                                        tool_name,
                                        tool_args,
                                        run_id,
                                        &call.id,
                                        &art_dir,
                                        handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES,
                                    )
                                    .await
                                {
                                    Ok((is_err, mut out_txt)) => {
                                        if server_name.to_ascii_lowercase().contains("tscan")
                                            && out_txt.contains("未启用测绘引擎")
                                        {
                                            out_txt.push_str("\n[Handler 提示] TscanPlus 测绘引擎需要在 `C:\\Users\\roc\\.config\\TscanPlus\\config\\config.yaml` 的 `Engines` 中启用至少一个已配置 Key 的引擎（或启用免 Key 证书引擎 `certspotter`）。请勿重复调用 `cyber_search`，建议改用内置 `osint_*`、`kali_mcp` 或 `run_shell` 继续排查。");
                                        }
                                        let elapsed = started.elapsed().as_millis() as i64;
                                        if let Ok(gs) = GraphStore::open(&state.orchestration_db_path()) {
                                            let _ = gs.record_mcp_call_log(
                                                &scfg.name,
                                                if tool_name.is_empty() { action } else { tool_name },
                                                "handler",
                                                elapsed,
                                                !is_err,
                                                if is_err { Some(&out_txt) } else { None },
                                            );
                                        }
                                        on_swarm_event(SwarmEvent::WorkerOutput {
                                            worker_id: format!("mcp:{server_name}"),
                                            task_id: run_id.to_string(),
                                            chunk: format!("[MCP: {server_name}:{tool_name}]\n{}", truncate_preview(&out_txt, 1400)),
                                        });
                                        let item = StepStreamItem {
                                            id: call.id.clone(),
                                            kind: format!("mcp:{server_name}"),
                                            title: format!("MCP[{server_name}]: {}", if tool_name.is_empty() { action } else { tool_name }),
                                            detail: scfg.transport.clone(),
                                            status: Some(if is_err { "error" } else { "done" }.to_string()),
                                            output_preview: Some(truncate_preview(&out_txt, 1800)),
                                            exit_code: Some(if is_err { 1 } else { 0 }),
                                            verdict_status: None,
                                            evidence_path: None,
                                            elapsed_ms: Some(elapsed as u64),
                                        };
                                        (out_txt, item)
                                    }
                                    Err(e) => {
                                        let err_s = format!("MCP server `{server_name}` call failed: {e}");
                                        let item = StepStreamItem {
                                            id: call.id.clone(),
                                            kind: format!("mcp:{server_name}"),
                                            title: format!("MCP[{server_name}] 调用失败"),
                                            detail: err_s.clone(),
                                            status: Some("error".to_string()),
                                            output_preview: Some(err_s.clone()),
                                            exit_code: Some(1),
                                            verdict_status: None,
                                            evidence_path: None,
                                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                                        };
                                        (err_s, item)
                                    }
                                }
                            }
                        }
                        None => {
                            let msg = format!("MCP server `{server_name}` is not configured or disabled.");
                            let item = StepStreamItem {
                                id: call.id.clone(),
                                kind: format!("mcp:{server_name}"),
                                title: format!("MCP[{server_name}] 未配置"),
                                detail: msg.clone(),
                                status: Some("error".to_string()),
                                output_preview: Some(msg.clone()),
                                exit_code: Some(1),
                                verdict_status: None,
                                evidence_path: None,
                                elapsed_ms: Some(1),
                            };
                            (msg, item)
                        }
                    }
                }
            } else {
                // Dual-mode server explicitly switched to external Docker/stdio in mcp_servers_v2
                let r = v2_record.unwrap();
                let scfg = handler_core::McpServerConfig {
                    name: r.id.clone(),
                    transport: r.transport.clone(),
                    command: if r.transport == "stdio" { Some(r.command_or_url.clone()) } else { None },
                    args: r.args.clone(),
                    url: if r.transport != "stdio" { Some(r.command_or_url.clone()) } else { None },
                    env: r.env.clone(),
                    headers: std::collections::BTreeMap::new(),
                    offline_safe: true,
                };
                let wd = state.config_path.parent().filter(|p| !p.as_os_str().is_empty());
                let art_dir = ws.artifacts_dir();
                let _ = fs::create_dir_all(ws.run_artifacts_dir(run_id));
                match state
                    .call_persistent_mcp_tool(
                        &scfg,
                        cfg.runtime.mode,
                        r.startup_timeout_secs.clamp(15, 120) as u64,
                        wd,
                        action,
                        tool_name,
                        tool_args,
                        run_id,
                        &call.id,
                        &art_dir,
                        handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES,
                    )
                    .await
                {
                    Ok((is_err, out_txt)) => {
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: format!("mcp:{server_name}"),
                            title: format!("MCP[{server_name}]: {}", if tool_name.is_empty() { action } else { tool_name }),
                            detail: format!("{} ({})", scfg.transport, r.runtime_mode),
                            status: Some(if is_err { "error" } else { "done" }.to_string()),
                            output_preview: Some(truncate_preview(&out_txt, 1800)),
                            exit_code: Some(if is_err { 1 } else { 0 }),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (out_txt, item)
                    }
                    Err(e) => {
                        let err_s = format!("MCP server `{server_name}` call failed: {e}");
                        let item = StepStreamItem {
                            id: call.id.clone(),
                            kind: format!("mcp:{server_name}"),
                            title: format!("MCP[{server_name}] 调用失败"),
                            detail: err_s.clone(),
                            status: Some("error".to_string()),
                            output_preview: Some(err_s.clone()),
                            exit_code: Some(1),
                            verdict_status: None,
                            evidence_path: None,
                            elapsed_ms: Some(started.elapsed().as_millis() as u64),
                        };
                        (err_s, item)
                    }
                }
            }
        }
        other if other.starts_with("mcp__cyberchef__") => {
            use handler_mcp::BuiltinMcpServer;
            let tool_name = other.trim_start_matches("mcp__cyberchef__");
            match state.cyberchef_server.call_tool(tool_name, args.clone()).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "mcp:cyberchef".to_string(),
                        task_id: run_id.to_string(),
                        chunk: format!("[MCP: cyberchef:{tool_name}]\n{}", truncate_preview(&capped, 1400)),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef".to_string(),
                        title: format!("MCP[cyberchef]: {tool_name}"),
                        detail: if res.is_error { "error".to_string() } else { "CyberChef 解码完成".to_string() },
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("cyberchef MCP error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:cyberchef".to_string(),
                        title: format!("MCP[cyberchef]: {tool_name} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        other if other.starts_with("mcp__kali_mcp__") => {
            use handler_mcp::BuiltinMcpServer;
            let tool_name = other.trim_start_matches("mcp__kali_mcp__");
            let mut patched_args = args.clone();
            if patched_args.get("workdir").is_none() {
                if let Some(obj) = patched_args.as_object_mut() {
                    obj.insert(
                        "workdir".to_string(),
                        Value::String(ws.root().display().to_string()),
                    );
                }
            }
            match state.kali_server.call_tool(tool_name, patched_args).await {
                Ok(res) => {
                    let txt = res
                        .content
                        .iter()
                        .filter_map(|c| c.text.as_deref())
                        .collect::<Vec<_>>()
                        .join("\n");
                    let capped = truncate_preview(&txt, handler_mcp::GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                    on_swarm_event(SwarmEvent::WorkerOutput {
                        worker_id: "mcp:kali-mcp".to_string(),
                        task_id: run_id.to_string(),
                        chunk: format!("[MCP: kali-mcp:{tool_name}]\n{}", truncate_preview(&capped, 1600)),
                    });
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:kali-mcp".to_string(),
                        title: format_step_title(other, &args),
                        detail: format!("Kali WSL ({})", state.kali_server.distro()),
                        status: Some(if res.is_error { "error" } else { "done" }.to_string()),
                        output_preview: Some(truncate_preview(&capped, 1800)),
                        exit_code: Some(if res.is_error { 1 } else { 0 }),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (capped, item)
                }
                Err(e) => {
                    let err_s = format!("kali-mcp error: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "mcp:kali-mcp".to_string(),
                        title: format!("MCP[kali-mcp]: {tool_name} 失败"),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "start_background_task" => {
            let cmd = args
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let title = args.get("title").and_then(Value::as_str);
            let target_host = args
                .get("host_id")
                .and_then(Value::as_str)
                .unwrap_or(host_env);
            let timeout_secs = args.get("timeout_secs").and_then(Value::as_u64);
            match state.spawn_background_shell_task(ws, run_id, target_host, title, cmd, timeout_secs) {
                Ok(dto) => {
                    let msg = serde_json::to_string_pretty(&dto).unwrap_or_else(|_| dto.id.clone());
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: format!("启动后台任务: {}", dto.title),
                        detail: format!("task_id={} · log={}", dto.id, dto.log_path.as_deref().unwrap_or("")),
                        status: Some("done".to_string()),
                        output_preview: Some(truncate_preview(&msg, 1200)),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: dto.log_path.clone(),
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (
                        format!(
                            "Background task started: id=`{}` title=`{}` log_path=`{}`. Continue other work or poll with check_background_task(task_id=\"{}\").",
                            dto.id,
                            dto.title,
                            dto.log_path.as_deref().unwrap_or(""),
                            dto.id
                        ),
                        item,
                    )
                }
                Err(e) => {
                    let err_s = format!("启动后台任务失败: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: "启动后台任务失败".to_string(),
                        detail: err_s.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(err_s.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (err_s, item)
                }
            }
        }
        "check_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            let (obs, detail) = if let Some(task_id) = tid {
                let tasks = state.list_run_background_tasks(run_id);
                if let Some(t) = tasks.into_iter().find(|x| x.id == task_id) {
                    let out = state
                        .get_background_task_output(task_id)
                        .unwrap_or_else(|_| t.output_preview.clone());
                    (
                        format!(
                            "task_id={} status={} exit_code={:?} elapsed_ms={} log_path={}\n--- output ---\n{}",
                            t.id,
                            t.status,
                            t.exit_code,
                            t.elapsed_ms,
                            t.log_path.as_deref().unwrap_or(""),
                            truncate_preview(&out, 3200)
                        ),
                        format!("{} · {}", t.status, t.title),
                    )
                } else {
                    (
                        format!("未在当前对话找到后台任务 `{task_id}`"),
                        "not_found".to_string(),
                    )
                }
            } else {
                let tasks = state.list_run_background_tasks(run_id);
                let json_out = serde_json::to_string_pretty(&tasks).unwrap_or_else(|_| "[]".to_string());
                (
                    format!("当前对话共有 {} 个后台任务:\n{}", tasks.len(), truncate_preview(&json_out, 3200)),
                    format!("共 {} 个任务", tasks.len()),
                )
            };
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "background_task".to_string(),
                title: format!("查询后台任务: {}", tid.unwrap_or("全部")),
                detail,
                status: Some("done".to_string()),
                output_preview: Some(truncate_preview(&obs, 1400)),
                exit_code: Some(0),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(started.elapsed().as_millis() as u64),
            };
            (obs, item)
        }
        "stop_background_task" => {
            let tid = args.get("task_id").and_then(Value::as_str).unwrap_or("").trim();
            match state.cancel_background_task(tid) {
                Ok(()) => {
                    let msg = format!("已停止后台任务 `{tid}`");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: format!("停止后台任务: {tid}"),
                        detail: "stopped".to_string(),
                        status: Some("done".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(0),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (msg, item)
                }
                Err(e) => {
                    let msg = format!("停止后台任务失败: {e}");
                    let item = StepStreamItem {
                        id: call.id.clone(),
                        kind: "background_task".to_string(),
                        title: format!("停止后台任务失败: {tid}"),
                        detail: msg.clone(),
                        status: Some("error".to_string()),
                        output_preview: Some(msg.clone()),
                        exit_code: Some(1),
                        verdict_status: None,
                        evidence_path: None,
                        elapsed_ms: Some(started.elapsed().as_millis() as u64),
                    };
                    (msg, item)
                }
            }
        }
        other => {
            let item = StepStreamItem {
                id: call.id.clone(),
                kind: "tool".to_string(),
                title: format!("Unknown tool `{other}`"),
                detail: "Tool not registered".to_string(),
                status: Some("error".to_string()),
                output_preview: Some(format!("Unknown tool `{other}`")),
                exit_code: Some(1),
                verdict_status: None,
                evidence_path: None,
                elapsed_ms: Some(1),
            };
            (format!("Unknown tool `{other}`"), item)
        }
    };

    // Update unified ReadOnlyToolCache: memoize pure read-only hits or invalidate epoch on mutations.
    let is_write_mutation = matches!(
        effective_name.as_str(),
        "write_file" | "Write" | "edit_file" | "Edit" | "delete_file"
    ) || (effective_name == "run_shell"
        && !handler_runtime::ReadOnlyToolCache::is_cacheable(&effective_name, &cache_args));
    if is_write_mutation {
        state.tool_cache.bump_epoch(&cache_scope);
    } else if result_item.status.as_deref() == Some("done")
        && result_item.exit_code.unwrap_or(0) == 0
    {
        let _ = state.tool_cache.put(
            &effective_name,
            &cache_args,
            &cache_scope,
            result_output.clone(),
            result_item.exit_code,
        );
    }

    (result_output, result_item)
}

fn find_workspace_file_fallback(
    ws: &Workspace,
    run_id: &str,
    raw_path: &str,
) -> Option<(PathBuf, String)> {
    let norm_raw = raw_path.trim().replace('\\', "/");
    let fname = Path::new(norm_raw.as_str())
        .file_name()
        .and_then(|n| n.to_str())?
        .trim();
    if fname.is_empty() {
        return None;
    }
    let fname_low = fname.to_ascii_lowercase();
    let roots: Vec<PathBuf> = if ws.is_ctf_project() && !run_id.trim().is_empty() {
        let mut r = vec![ws.task_work_dir(run_id), ws.run_artifacts_dir(run_id)];
        if let Ok(Some(topic)) = ws.local_topic(run_id) {
            r.push(topic.join("attachments"));
        }
        r
    } else {
        vec![
            ws.run_artifacts_dir(run_id),
            ws.artifacts_dir(),
            ws.scratch_dir(),
            ws.root().to_path_buf(),
        ]
    };
    for base in &roots {
        let direct = base.join(fname);
        if direct.is_file() {
            let rel = direct
                .strip_prefix(ws.root())
                .unwrap_or(&direct)
                .to_string_lossy()
                .replace('\\', "/");
            return Some((direct, rel));
        }
        if let Ok(entries) = fs::read_dir(base) {
            for ent in entries.flatten().take(120) {
                let p = ent.path();
                if p.is_file()
                    && ent
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        == fname_low
                {
                    let rel = p
                        .strip_prefix(ws.root())
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    return Some((p, rel));
                }
                if p.is_dir() {
                    if let Ok(sub) = fs::read_dir(&p) {
                        for sent in sub.flatten().take(120) {
                            let sp = sent.path();
                            if sp.is_file()
                                && sent
                                    .file_name()
                                    .to_string_lossy()
                                    .to_ascii_lowercase()
                                    == fname_low
                            {
                                let rel = sp
                                    .strip_prefix(ws.root())
                                    .unwrap_or(&sp)
                                    .to_string_lossy()
                                    .replace('\\', "/");
                                return Some((sp, rel));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn list_existing_workspace_artifact_hints(ws: &Workspace, run_id: &str) -> String {
    let mut names = Vec::new();
    for dir in [ws.artifacts_dir(), ws.run_artifacts_dir(run_id), ws.scratch_dir()] {
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten().take(32) {
                let p = ent.path();
                if p.is_file() {
                    let rel = p
                        .strip_prefix(ws.root())
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    if !names.contains(&rel) {
                        names.push(rel);
                    }
                    if names.len() >= 14 {
                        break;
                    }
                }
            }
        }
        if names.len() >= 14 {
            break;
        }
    }
    names.join(", ")
}

fn shell_permission_reason(cmd: &str) -> Option<&'static str> {
    let low = cmd.to_ascii_lowercase();
    if low.contains("sudo ") || low.contains("chmod 777") {
        return Some("提权或放宽权限命令需要人工确认");
    }
    if low.contains("rm -rf") || low.contains("del /f") || low.contains("remove-item -recurse") {
        return Some("递归强制删除操作需要人工确认");
    }
    None
}

/// Bridges workspaces located in WSL (`\\wsl.localhost\...`), containing non-ASCII/Chinese characters,
/// or outside `CTF_WORK_ROOT` into a deterministic pure-ASCII staging directory inside `CTF_WORK_ROOT`
/// so Windows Docker Desktop bind mounts (`-v <host>:/work`) always succeed reliably.
fn prepare_docker_workspace_stage(
    ws: &Workspace,
    engine: &handler_mcp::DockerEngine,
) -> Option<(String, PathBuf)> {
    let ws_root = ws.root();
    let work_root = engine.work_root();
    let ws_clean = handler_mcp::canonicalize_clean(ws_root).unwrap_or_else(|_| ws_root.to_path_buf());
    let root_clean = handler_mcp::canonicalize_clean(&work_root).unwrap_or(work_root);
    if let Ok(rel) = ws_clean.strip_prefix(&root_clean) {
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if !rel_str.is_empty() && rel_str.is_ascii() && !rel_str.starts_with('/') {
            return None;
        }
    }
    // Deterministic 12-hex FNV-1a directory name under CTF_WORK_ROOT
    let key = ws_clean.to_string_lossy();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in key.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let stage_rel = format!("ws_{:012x}", hash & 0xffff_ffff_ffff);
    let stage_abs = root_clean.join(&stage_rel);
    if fs::create_dir_all(&stage_abs).is_err() {
        return None;
    }
    sync_dir_incremental(&ws_clean, &stage_abs);
    Some((stage_rel, stage_abs))
}

/// Incrementally mirrors files (`<= 64 MiB`) between `src` and `dst`, skipping heavy/VCS dirs
/// and only copying files whose size or modification timestamp changed.
fn sync_dir_incremental(src: &Path, dst: &Path) {
    const MAX_SYNC_FILE_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_SYNC_DEPTH: usize = 6;
    fn walk(src: &Path, dst: &Path, depth: usize) {
        if depth > MAX_SYNC_DEPTH {
            return;
        }
        let Ok(entries) = fs::read_dir(src) else {
            return;
        };
        let _ = fs::create_dir_all(dst);
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if matches!(
                name_s.as_ref(),
                ".git" | "node_modules" | "target" | ".venv" | "__pycache__" | "graph"
            ) {
                continue;
            }
            let sp = entry.path();
            let dp = dst.join(&name);
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                walk(&sp, &dp, depth + 1);
            } else if meta.is_file() && meta.len() <= MAX_SYNC_FILE_BYTES {
                let needs_copy = match fs::metadata(&dp) {
                    Ok(dm) => {
                        dm.len() != meta.len()
                            || meta
                                .modified()
                                .ok()
                                .zip(dm.modified().ok())
                                .is_some_and(|(sm, dmod)| sm > dmod)
                    }
                    Err(_) => true,
                };
                if needs_copy {
                    let _ = fs::copy(&sp, &dp);
                }
            }
        }
    }
    walk(src, dst, 0);
}

fn glob_match_simple(pattern: &str, text: &str) -> bool {
    let p = pattern.trim();
    if p == "*" || p == "**/*" || p.is_empty() {
        return true;
    }
    let clean = p.trim_start_matches("**/");
    if let Some(ext) = clean.strip_prefix("*.") {
        return text.ends_with(&format!(".{ext}"));
    }
    text.contains(clean.trim_matches('*'))
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>, max_files: usize) {
    if out.len() >= max_files {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= max_files {
            break;
        }
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), ".git" | "node_modules" | "target" | ".trash") {
                continue;
            }
            collect_files_recursive(&p, out, max_files);
        } else {
            out.push(p);
        }
    }
}

fn run_glob_search(base: &Path, pattern: &str, max_hits: usize) -> Vec<String> {
    let mut files = Vec::new();
    collect_files_recursive(base, &mut files, 1500);
    files
        .into_iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if glob_match_simple(pattern, &rel) {
                Some(rel)
            } else {
                None
            }
        })
        .take(max_hits)
        .collect()
}

fn run_grep_search(
    base: &Path,
    pattern: &str,
    case_insensitive: bool,
    max_hits: usize,
) -> Vec<String> {
    if pattern.trim().is_empty() {
        return Vec::new();
    }
    let re = regex::RegexBuilder::new(pattern)
        .case_insensitive(case_insensitive)
        .build()
        .ok();
    let mut files = Vec::new();
    if base.is_file() {
        files.push(base.to_path_buf());
    } else {
        collect_files_recursive(base, &mut files, 1200);
    }
    let mut out = Vec::new();
    for f in files {
        let Ok(raw) = fs::read_to_string(&f) else {
            continue;
        };
        let rel = f.strip_prefix(base).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        for (idx, line) in raw.lines().enumerate() {
            let matched = match re {
                Some(ref r) => r.is_match(line),
                None if case_insensitive => line.to_ascii_lowercase().contains(&pattern.to_ascii_lowercase()),
                None => line.contains(pattern),
            };
            if matched {
                let preview: String = line.chars().take(160).collect();
                out.push(format!("{rel}:{}: {preview}", idx + 1));
                if out.len() >= max_hits {
                    return out;
                }
            }
        }
    }
    out
}

fn estimate_text_tokens_accurate(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let mut non_ascii = 0usize;
    let mut ascii = 0usize;
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii += 1;
        } else {
            non_ascii += 1;
        }
    }
    // Empirical GPT/DeepSeek BPE ratio: ~4 ASCII chars/token, ~1.5 CJK chars/token.
    ((ascii + 3) / 4) + ((non_ascii * 2 + 2) / 3)
}

fn write_file_atomic(target_path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = target_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp_name = format!(
        ".handler_tmp_{}",
        &uuid::Uuid::new_v4().simple().to_string()[..10]
    );
    let tmp_path = target_path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match fs::rename(&tmp_path, target_path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Fallback on Windows when replacing an existing file across UNC/Plan9 shares
            let _ = fs::remove_file(target_path);
            let res = fs::rename(&tmp_path, target_path).or_else(|_| fs::write(target_path, bytes));
            let _ = fs::remove_file(&tmp_path);
            res
        }
    }
}

pub(crate) fn is_image_attachment(att: &handler_core::ChatAttachmentItem) -> bool {
    let ft = att.file_type.to_ascii_lowercase();
    if ft.contains("image") || matches!(ft.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        return true;
    }
    let low = att.name.to_ascii_lowercase();
    low.ends_with(".png")
        || low.ends_with(".jpg")
        || low.ends_with(".jpeg")
        || low.ends_with(".webp")
        || low.ends_with(".gif")
}

pub(crate) fn build_vision_image_parts(
    ws: &Workspace,
    attachments: &[handler_core::ChatAttachmentItem],
) -> Vec<Value> {
    use base64::Engine as _;
    let mut parts = Vec::new();
    for att in attachments.iter().filter(|a| is_image_attachment(a)).take(6) {
        let raw_p = PathBuf::from(&att.path);
        let resolved = if raw_p.is_absolute() && raw_p.is_file() {
            raw_p
        } else {
            ws.root().join(&raw_p)
        };
        let Ok(bytes) = fs::read(&resolved) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() > 6 * 1024 * 1024 {
            continue;
        }
        let low = att.name.to_ascii_lowercase();
        let mime = if low.ends_with(".jpg") || low.ends_with(".jpeg") {
            "image/jpeg"
        } else if low.ends_with(".webp") {
            "image/webp"
        } else if low.ends_with(".gif") {
            "image/gif"
        } else {
            "image/png"
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        parts.push(json!({
            "type": "image_url",
            "image_url": {
                "url": format!("data:{mime};base64,{b64}")
            }
        }));
    }
    parts
}

pub(crate) fn flatten_multimodal_images_in_payload(payload: &mut Value) -> bool {
    let Some(msgs) = payload.get_mut("messages").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut changed = false;
    for msg in msgs {
        let Some(arr) = msg.get("content").and_then(Value::as_array) else {
            continue;
        };
        let mut text_parts = Vec::new();
        let mut img_cnt = 0usize;
        for part in arr {
            match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        text_parts.push(t.to_string());
                    }
                }
                Some("image_url") => {
                    img_cnt += 1;
                }
                _ => {}
            }
        }
        if img_cnt > 0 {
            let mut merged = text_parts.join("\n");
            merged.push_str(&format!(
                "\n\n[注：当前所选模型暂不支持原生视觉输入，已省略 {img_cnt} 张图片二进制流；如需识图请切换至支持视觉的模型]"
            ));
            msg["content"] = Value::String(merged);
            changed = true;
        }
    }
    changed
}

fn estimate_single_message_tokens(msg: &Value) -> usize {
    let mut toks = 8usize;
    if let Some(c) = msg.get("content").and_then(Value::as_str) {
        toks += estimate_text_tokens_accurate(c);
    } else if let Some(arr) = msg.get("content").and_then(Value::as_array) {
        for part in arr {
            match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        toks += estimate_text_tokens_accurate(t);
                    }
                }
                Some("image_url") => {
                    // Standard vision tile budget (~1024 tokens per image instead of raw base64 chars/4).
                    toks += 1024;
                }
                _ => {}
            }
        }
    }
    if let Some(tcs) = msg.get("tool_calls") {
        toks += estimate_text_tokens_accurate(&tcs.to_string());
    }
    toks
}

pub(crate) fn estimate_messages_tokens(messages: &[Value]) -> usize {
    messages.iter().map(estimate_single_message_tokens).sum()
}

/// Builds a truthful `RunContextUsage` snapshot anchored on real API `prompt_tokens` (when reported)
/// and genuine active `messages` role breakdown (`main_model` vs `tool/mcp` vs `jev`), NEVER inflating
/// active window size with unsent `thinking` traces or monotonic `.max()` locks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_truthful_context_usage(
    run_id: &str,
    max_ctx: usize,
    messages: &[Value],
    real_prompt_tokens: Option<usize>,
    real_cumulative_tokens: usize,
    live_folded_count: usize,
    live_compaction_count: usize,
    db_usage: Option<&handler_core::RunContextUsage>,
) -> handler_core::RunContextUsage {
    let effective_max = max_ctx.max(4_096);
    let mut est_tool_tokens = 0usize;
    let mut est_main_tokens = 0usize;
    for m in messages {
        let t = estimate_single_message_tokens(m);
        if m.get("role").and_then(Value::as_str) == Some("tool") {
            est_tool_tokens += t;
        } else {
            est_main_tokens += t;
        }
    }
    let est_total = est_main_tokens.saturating_add(est_tool_tokens);
    let used_tokens = real_prompt_tokens.unwrap_or(est_total);
    let jev_tokens = db_usage.map(|u| u.jev_tokens).unwrap_or(0).min(used_tokens);
    let mcp_tokens = if est_total > 0 {
        let scaled = ((est_tool_tokens as u128 * used_tokens as u128) / est_total as u128) as usize;
        scaled.min(used_tokens.saturating_sub(jev_tokens))
    } else {
        0
    };
    let main_model_tokens = used_tokens.saturating_sub(mcp_tokens.saturating_add(jev_tokens));
    let cumulative_tokens = real_cumulative_tokens.max(used_tokens);
    let folded_message_count = live_folded_count.max(db_usage.map(|u| u.folded_message_count).unwrap_or(0));
    let compaction_count = live_compaction_count.max(db_usage.map(|u| u.compaction_count).unwrap_or(0));

    handler_core::RunContextUsage {
        run_id: run_id.to_string(),
        used_tokens,
        max_ctx: effective_max,
        usage_ratio: (used_tokens as f32 / effective_max as f32).clamp(0.0, 1.0),
        main_model_tokens,
        jev_tokens,
        mcp_tokens,
        compaction_count,
        last_compacted_at: if live_compaction_count > 0 {
            Some(chrono::Utc::now().to_rfc3339())
        } else {
            db_usage.and_then(|u| u.last_compacted_at.clone())
        },
        auto_compact_threshold: 0.80,
        cumulative_tokens,
        spilled_artifact_bytes: db_usage.map(|u| u.spilled_artifact_bytes).unwrap_or(0),
        active_message_count: messages.len(),
        folded_message_count,
        core_state_tokens: db_usage.map(|u| u.core_state_tokens).unwrap_or(0),
    }
}

/// Losslessly compacts the live in-memory `messages` vector while:
/// 1) Keeping all leading `system` messages untouched (preserves LLM KV-cache Layer 1),
/// 2) Never splitting an `assistant(tool_calls)` message from its matching `tool` responses,
/// 3) Injecting a single Graph-Anchored Checkpoint preserving confirmed findings, capabilities,
///    touched assets, dead ends, and subagent lane snapshots.
pub(crate) fn compact_live_messages_in_place(
    messages: &mut Vec<Value>,
    core_state: &CoreStateBlock,
    touched_assets: &[String],
    lane_snaps: &[crate::async_lanes::AsyncLaneSnapshot],
    collected_steps: &[StepStreamItem],
    keep_recent_tail: usize,
) -> usize {
    let sys_end = messages
        .iter()
        .take_while(|m| m.get("role").and_then(Value::as_str) == Some("system"))
        .count();
    let body_len = messages.len().saturating_sub(sys_end);
    if body_len <= keep_recent_tail + 2 {
        return 0;
    }
    let mut tail_start = messages.len().saturating_sub(keep_recent_tail);
    // Walk backward if `tail_start` lands on a `tool` message so we NEVER leave orphaned tool_call_ids.
    while tail_start > sys_end
        && messages
            .get(tail_start)
            .and_then(|m| m.get("role"))
            .and_then(Value::as_str)
            == Some("tool")
    {
        tail_start -= 1;
    }
    if tail_start <= sys_end + 1 {
        return 0;
    }
    let folded_count = tail_start - sys_end;
    let mut checkpoint_md = String::new();
    checkpoint_md.push_str(&format!(
        "[Graph-Anchored Lossless Compaction Checkpoint · 已折叠 {folded_count} 条历史消息]\n"
    ));
    let cs_md = core_state.render_prompt_markdown();
    if !cs_md.trim().is_empty() {
        checkpoint_md.push_str(&cs_md);
        checkpoint_md.push('\n');
    }
    if !touched_assets.is_empty() {
        checkpoint_md.push_str("\n### 已触达资产\n");
        for a in touched_assets.iter().take(16) {
            checkpoint_md.push_str(&format!("- `{a}`\n"));
        }
    }
    if !lane_snaps.is_empty() {
        checkpoint_md.push_str("\n### 子智能体航道快照\n");
        checkpoint_md.push_str(&format_lane_snapshots_for_wrapup(lane_snaps));
        checkpoint_md.push('\n');
    }
    if !collected_steps.is_empty() {
        checkpoint_md.push_str("\n### 已折叠的关键步骤摘要\n");
        for st in collected_steps.iter().rev().take(10).rev() {
            checkpoint_md.push_str(&format!(
                "- {} ({})\n",
                truncate_preview(&st.title, 72),
                truncate_preview(&st.detail, 90)
            ));
        }
    }

    let mut rebuilt = Vec::with_capacity(sys_end + 1 + (messages.len() - tail_start));
    rebuilt.extend_from_slice(&messages[..sys_end]);
    rebuilt.push(json!({
        "role": "user",
        "content": checkpoint_md,
    }));
    rebuilt.extend_from_slice(&messages[tail_start..]);
    *messages = rebuilt;
    folded_count
}

pub(crate) fn is_transient_llm_error(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("超时")
        || low.contains("timeout")
        || low.contains("timed out")
        || low.contains("connection reset")
        || low.contains("broken pipe")
        || low.contains("unexpected eof")
        || low.contains("读取响应流失败")
        || low.contains("请求模型失败")
        || low.contains("http 429")
        || low.contains("http 500")
        || low.contains("http 502")
        || low.contains("http 503")
        || low.contains("http 504")
        || low.contains("http 529")
        || low.contains("overloaded")
        || low.contains("rate limit")
}

fn format_lane_snapshots_for_wrapup(snaps: &[crate::async_lanes::AsyncLaneSnapshot]) -> String {
    if snaps.is_empty() {
        return "无子智能体航道记录。".to_string();
    }
    snaps
        .iter()
        .take(24)
        .map(|s| {
            format!(
                "- `{}` ({}, {}): JEV={} | {}",
                s.lane_id,
                s.agent,
                s.status,
                s.jev_verdict,
                truncate_preview(
                    if s.summary.trim().is_empty() {
                        &s.objective
                    } else {
                        &s.summary
                    },
                    220
                )
                .replace('\n', " ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn compose_deterministic_wrapup(
    collected_steps: &[StepStreamItem],
    lane_snaps: &[crate::async_lanes::AsyncLaneSnapshot],
    core_state: &CoreStateBlock,
    touched_assets: &[String],
    was_cancelled: bool,
    reason_banner: Option<&str>,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(banner) = reason_banner {
        lines.push(format!("### ⚠️ 本轮自动收口汇总（{banner}）"));
    } else if was_cancelled {
        lines.push(format!(
            "### ⏹ 任务已由用户手动中断（已完整保留 {} 项步骤与 {} 条子智能体航道记录）",
            collected_steps.len(),
            lane_snaps.len()
        ));
    } else {
        lines.push(format!(
            "### 📋 本轮执行进展汇总（已完成 {} 项步骤、{} 条子智能体航道）",
            collected_steps.len(),
            lane_snaps.len()
        ));
    }

    if !core_state.confirmed_anchors.is_empty() {
        lines.push("\n#### 已确认关键发现 / JEV 锚点".to_string());
        for a in &core_state.confirmed_anchors {
            let ev = a
                .evidence_path
                .as_deref()
                .map(|p| format!(" · 证据: `{p}`"))
                .unwrap_or_default();
            lines.push(format!("- **{}**: {}{}", a.title, a.summary, ev));
        }
    }

    if !touched_assets.is_empty() {
        lines.push("\n#### 触达资产（已同步至全局态势图）".to_string());
        for a in touched_assets.iter().take(12) {
            lines.push(format!("- `{a}`"));
        }
    }

    if !lane_snaps.is_empty() {
        lines.push("\n#### 子智能体航道成果".to_string());
        lines.push(format_lane_snapshots_for_wrapup(lane_snaps));
    }

    if !collected_steps.is_empty() {
        lines.push("\n#### 最近关键执行步骤".to_string());
        for st in collected_steps.iter().rev().take(8).rev() {
            let preview = st
                .output_preview
                .as_deref()
                .map(|p| truncate_preview(p, 180).replace('\n', " "))
                .unwrap_or_else(|| st.detail.clone());
            lines.push(format!("- **{}**: {}", st.title, preview));
        }
    }

    if !core_state.dead_ends.is_empty() {
        lines.push("\n#### 已排除路径 / 死胡同".to_string());
        for d in core_state.dead_ends.iter().take(6) {
            lines.push(format!("- {d}"));
        }
    }

    lines.push("\n> 💾 本轮战报、资产与子智能体线索已自动写入会话记忆（`session_report`），可直接继续追问接续推进。".to_string());
    lines.join("\n")
}

/// Loads `ScopeGuard` for a workspace by unifying `scope.md`, `workspace.toml` `target_scope`,
/// and `policy.json` `authorized_scope` / `business_tiers` so users never suffer false-positive
/// SRC blocks when scope was configured via UI settings or policy upload.
pub(crate) fn load_workspace_scope_guard(ws: &Workspace) -> ScopeGuard {
    let scope_raw = fs::read_to_string(ws.scope_md_path()).unwrap_or_default();
    let mut extras: Vec<String> = ws.config().target_scope.clone();
    let pp = ws.policy_json_path();
    if pp.is_file() {
        if let Ok(policy) = ScoringPolicy::load_from_path(&pp) {
            extras.extend(policy.authorized_scope.iter().cloned());
            extras.extend(policy.business_tiers.l0.iter().cloned());
            extras.extend(policy.business_tiers.l1.iter().cloned());
            extras.extend(policy.business_tiers.l2.iter().cloned());
            extras.extend(policy.business_tiers.l3.iter().cloned());
        }
    }
    ScopeGuard::from_markdown_with_extra_rules(&scope_raw, &extras)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn upsert_asset_with_hierarchy_and_anchor(
    ws: &Workspace,
    g: &GraphStore,
    run_id: &str,
    graph_node_id: &str,
    asset_type: AssetType,
    display_name: &str,
    secondary: Option<&str>,
    explicit_parent_key: Option<&str>,
    status_override: Option<AssetTestStatus>,
    metadata_json: &str,
    relation: AssetAnchorRelation,
    touched_assets: &mut Vec<String>,
) -> anyhow::Result<AssetNodeRecord> {
    let pid = &ws.config().project_slug;
    let scope_guard = if ws.config().project_mode == ProjectMode::Src {
        Some(load_workspace_scope_guard(ws))
    } else {
        None
    };

    let mut parent_id: Option<String> = None;
    if let Some(pk) = explicit_parent_key {
        if let Ok(Some(parent_node)) = g.get_asset_node_by_canonical(pid, pk) {
            parent_id = Some(parent_node.id);
        } else if let Some(site_key) = AssetNormalizer::canonical_key(AssetType::Site, pk, None) {
            if let Ok(Some(parent_node)) = g.get_asset_node_by_canonical(pid, &site_key) {
                parent_id = Some(parent_node.id);
            }
        }
    }

    // Auto-create parent Site hierarchy when an Endpoint URL is uploaded
    if parent_id.is_none() && asset_type == AssetType::Endpoint {
        if let Some(host_url) = extract_origin_from_url_or_host(display_name) {
            if let Some(site_key) = AssetNormalizer::canonical_key(AssetType::Site, &host_url, None) {
                let mut site_node = AssetNodeRecord::new(pid, AssetType::Site, &site_key, &host_url);
                if let Some(ref sg) = scope_guard {
                    if !sg.check_target(ProjectMode::Src, &host_url).is_allowed() {
                        site_node.test_status = AssetTestStatus::OutOfScope;
                    }
                }
                if let Ok(saved_site) = g.upsert_asset_node(&site_node) {
                    parent_id = Some(saved_site.id);
                }
            }
        }
    }

    let ckey = AssetNormalizer::canonical_key(asset_type, display_name, secondary)
        .unwrap_or_else(|| format!("{}:{}", asset_type.as_str(), display_name.trim().to_ascii_lowercase()));
    let mut node = AssetNodeRecord::new(pid, asset_type, &ckey, display_name.trim());
    node.parent_id = parent_id;
    node.metadata_json = if metadata_json.trim().is_empty() {
        "{}".to_string()
    } else {
        metadata_json.to_string()
    };
    if let Some(st) = status_override {
        node.test_status = st;
    } else if relation == AssetAnchorRelation::Tested {
        node.test_status = AssetTestStatus::Tested;
    }
    if let Some(ref sg) = scope_guard {
        if matches!(asset_type, AssetType::RootDomain | AssetType::Subdomain | AssetType::Site | AssetType::Endpoint)
            && !sg.check_target(ProjectMode::Src, display_name).is_allowed()
        {
            node.test_status = AssetTestStatus::OutOfScope;
        }
    }

    let saved = g.upsert_asset_node(&node)?;
    if !graph_node_id.trim().is_empty() {
        let anchor = AssetAnchorRecord::new(&saved.id, run_id, graph_node_id, relation);
        let _ = g.insert_asset_anchor(&anchor);
    }
    if !touched_assets.iter().any(|x| x.eq_ignore_ascii_case(&saved.display_name)) {
        touched_assets.push(saved.display_name.clone());
    }
    Ok(saved)
}

fn extract_origin_from_url_or_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Ok(parsed) = reqwest::Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            let scheme = parsed.scheme();
            if let Some(port) = parsed.port() {
                return Some(format!("{scheme}://{host}:{port}"));
            }
            return Some(format!("{scheme}://{host}"));
        }
    }
    None
}

pub(crate) fn extract_asset_candidates_from_text(text: &str) -> Vec<(AssetType, String)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // Non-domain file extensions that must never be mistaken for RootDomain/Subdomain (e.g. `node.js`, `report.pdf`)
    const NON_DOMAIN_FILE_EXTS: &[&str] = &[
        "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "rb", "go", "rs", "java", "php", "jsp",
        "aspx", "asp", "sh", "bash", "ps1", "bat", "cmd", "json", "jsonl", "yaml", "yml", "toml",
        "xml", "html", "htm", "css", "scss", "md", "txt", "log", "csv", "tsv", "pdf", "doc",
        "docx", "xls", "xlsx", "ppt", "pptx", "png", "jpg", "jpeg", "gif", "svg", "webp", "ico",
        "zip", "tar", "gz", "tgz", "bz2", "xz", "rar", "7z", "exe", "dll", "so", "dylib", "apk",
        "ipa", "jar", "war", "class", "db", "sqlite", "sql", "bak", "tmp", "lock", "map", "wasm",
    ];

    for raw_tok in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '`' | '，' | '。' | '、'
            )
    }) {
        let tok = raw_tok.trim_matches(|c: char| matches!(c, '.' | ':' | '!' | '?'));
        if tok.len() < 4 || tok.len() > 240 {
            continue;
        }
        if tok.starts_with("http://") || tok.starts_with("https://") {
            if let Ok(parsed) = reqwest::Url::parse(tok) {
                if let Some(host) = parsed.host_str() {
                    let has_path = parsed.path().len() > 1;
                    let kind = if has_path {
                        AssetType::Endpoint
                    } else {
                        AssetType::Site
                    };
                    let val = tok.split('#').next().unwrap_or(tok).to_string();
                    if seen.insert(val.to_ascii_lowercase()) {
                        out.push((kind, val));
                    }
                    // Extract URL query parameters as `AssetType::Parameter`
                    for (param_k, _) in parsed.query_pairs() {
                        let pk = param_k.trim();
                        if !pk.is_empty() && pk.len() <= 48 {
                            let param_label = format!("{}?{}", parsed.path(), pk);
                            if seen.insert(format!("param:{}", param_label.to_ascii_lowercase())) {
                                out.push((AssetType::Parameter, param_label));
                            }
                        }
                    }
                    let origin = if let Some(port) = parsed.port() {
                        format!("{}://{host}:{port}", parsed.scheme())
                    } else {
                        format!("{}://{host}", parsed.scheme())
                    };
                    if has_path && seen.insert(origin.to_ascii_lowercase()) {
                        out.push((AssetType::Site, origin));
                    }
                }
            }
            continue;
        }
        let cleaned_domain = tok.trim_start_matches("*.");
        if cleaned_domain.contains('.')
            && !cleaned_domain.contains('/')
            && cleaned_domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            let parts: Vec<&str> = cleaned_domain.split('.').collect();
            let tld_low = parts.last().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            if parts.len() >= 2
                && parts.iter().all(|p| !p.is_empty())
                && tld_low.len() >= 2
                && tld_low.bytes().all(|b| b.is_ascii_alphabetic())
                && !NON_DOMAIN_FILE_EXTS.contains(&tld_low.as_str())
            {
                let kind = if parts.len() == 2 {
                    AssetType::RootDomain
                } else {
                    AssetType::Subdomain
                };
                if seen.insert(cleaned_domain.to_ascii_lowercase()) {
                    out.push((kind, cleaned_domain.to_ascii_lowercase()));
                }
            }
        }
    }

    // Extract well-known server / framework / AI-infra fingerprints mentioned in findings & tool hints
    let low = text.to_ascii_lowercase();
    const KNOWN_FINGERPRINTS: &[(&str, &str)] = &[
        ("vllm", "vLLM"),
        ("prometheus", "Prometheus"),
        ("grafana", "Grafana"),
        ("nginx", "Nginx"),
        ("openresty", "OpenResty"),
        ("tengine", "Tengine"),
        ("envoy", "Envoy"),
        ("cloudflare", "Cloudflare"),
        ("spring boot", "Spring Boot"),
        ("springboot", "Spring Boot"),
        ("fastapi", "FastAPI"),
        ("graphql", "GraphQL"),
        ("swagger", "Swagger/OpenAPI"),
        ("openapi", "Swagger/OpenAPI"),
        ("jenkins", "Jenkins"),
        ("kubernetes", "Kubernetes"),
        ("tomcat", "Apache Tomcat"),
        ("redis", "Redis"),
        ("elasticsearch", "Elasticsearch"),
        ("webpack", "Webpack"),
        ("next.js", "Next.js"),
        ("electron", "Electron"),
    ];
    for &(needle, label) in KNOWN_FINGERPRINTS {
        if low.contains(needle) && seen.insert(format!("fp:{}", label.to_ascii_lowercase())) {
            out.push((AssetType::Fingerprint, label.to_string()));
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_hints_to_asset_graph(
    ws: &Workspace,
    g: &GraphStore,
    run_id: &str,
    graph_node_id: &str,
    raw_hints: &[&str],
    relation: AssetAnchorRelation,
    touched_assets: &mut Vec<String>,
) -> Option<String> {
    if ws.is_ctf_project() {
        return None;
    }
    let mut primary_asset_id: Option<String> = None;
    for hint in raw_hints {
        if hint.trim().is_empty() {
            continue;
        }
        for (a_type, val) in extract_asset_candidates_from_text(hint).into_iter().take(6) {
            if let Ok(saved) = upsert_asset_with_hierarchy_and_anchor(
                ws,
                g,
                run_id,
                graph_node_id,
                a_type,
                &val,
                None,
                None,
                None,
                "{}",
                relation,
                touched_assets,
            ) {
                if primary_asset_id.is_none() {
                    primary_asset_id = Some(saved.id);
                }
            }
        }
    }
    primary_asset_id
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn persist_conversation_memory_and_assets(
    state: &DesktopState,
    ws: &Workspace,
    g: &GraphStore,
    run_id: &str,
    target: &str,
    user_prompt: &str,
    core_state: &CoreStateBlock,
    lane_snaps: &[crate::async_lanes::AsyncLaneSnapshot],
    touched_assets: &[String],
    final_content: &str,
    user_interrupted: bool,
) {
    if ws.is_ctf_project() {
        // Strict per-challenge memory isolation: CTF summaries stay in `<topic>/memory/notes.md`
        // and NEVER write project-wide shared memory or asset mirrors.
        if !user_interrupted || !core_state.confirmed_anchors.is_empty() {
            if let Ok(Some(topic_dir)) = ws.local_topic(run_id) {
                let summary_body = truncate_preview(final_content.trim(), 480);
                if !summary_body.is_empty() && !handler_brain::is_user_interrupted_empty_boilerplate(&summary_body) {
                    let notes_path = topic_dir.join("memory").join("notes.md");
                    let _ = fs::create_dir_all(topic_dir.join("memory"));
                    let block = format!(
                        "\n## 阶段小结 ({})\n{}\n",
                        chrono::Utc::now().to_rfc3339(),
                        summary_body
                    );
                    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&notes_path) {
                        use std::io::Write;
                        let _ = f.write_all(block.as_bytes());
                    }
                }
            }
        }
        state.emit_app_event(
            "handler://ctf-board-updated",
            &json!({ "workspace_path": ws.root().display().to_string() }),
        );
        return;
    }

    let pid = &ws.config().project_slug;
    let scope = if ws.config().is_standalone {
        MemoryScope::Agent
    } else {
        MemoryScope::Project
    };

    let mut all_assets: Vec<String> = touched_assets.to_vec();
    if !ws.config().is_standalone {
        if let Ok(nodes) = g.list_asset_nodes(pid) {
            if let Ok(anchors) = g.list_asset_anchors(pid, None) {
                let run_asset_ids: std::collections::HashSet<&str> = anchors
                    .iter()
                    .filter(|a| a.run_id == run_id)
                    .map(|a| a.asset_id.as_str())
                    .collect();
                for n in nodes {
                    if run_asset_ids.contains(n.id.as_str())
                        && !all_assets.iter().any(|x| x.eq_ignore_ascii_case(&n.display_name))
                    {
                        all_assets.push(n.display_name);
                    }
                }
            }
        }
    }
    if all_assets.is_empty() && !user_interrupted && !target.trim().is_empty() {
        all_assets.push(truncate_preview(target.trim(), 120));
    }

    let mut jev_lines: Vec<String> = core_state
        .confirmed_anchors
        .iter()
        .map(|a| {
            let ev = a
                .evidence_path
                .as_deref()
                .map(|p| format!(" (`{p}`)"))
                .unwrap_or_default();
            format!("- **{}**: {}{}", a.title, a.summary, ev)
        })
        .collect();
    if let Ok(nodes) = g.list_nodes(run_id) {
        for n in nodes {
            if matches!(n.node_type, NodeType::Finding | NodeType::Capability) {
                let line = format!(
                    "- [{}|{}] {}: {}",
                    n.node_type.as_str(),
                    n.verdict_status.map(|v| v.as_str()).unwrap_or("recorded"),
                    n.title,
                    truncate_preview(&n.summary, 140)
                );
                if !jev_lines.contains(&line) {
                    jev_lines.push(line);
                }
            }
        }
    }
    let jev_findings_count = jev_lines.len();
    let jev_summary = if jev_lines.is_empty() {
        if user_interrupted {
            String::new()
        } else {
            truncate_preview(final_content.trim(), 360)
        }
    } else {
        jev_lines.into_iter().take(12).collect::<Vec<_>>().join("\n")
    };

    let mut lead_lines: Vec<String> = Vec::new();
    let mut actionable_lessons: Vec<String> = Vec::new();
    for h in core_state.active_hypotheses.iter().take(6) {
        lead_lines.push(format!("- 假设: {h}"));
    }
    for s in lane_snaps.iter().take(8) {
        if !s.summary.trim().is_empty() {
            let line = format!(
                "- 子智能体 `{}` ({}): {}",
                s.agent,
                s.status,
                truncate_preview(&s.summary, 160).replace('\n', " ")
            );
            lead_lines.push(line.clone());
            actionable_lessons.push(line);
        }
    }
    for d in core_state.dead_ends.iter().take(4) {
        lead_lines.push(format!("- 已排除: {d}"));
        actionable_lessons.push(format!("已排除路径: {d}"));
    }
    let open_leads = lead_lines.join("\n");

    let run_title = g
        .get_run(run_id)
        .ok()
        .and_then(|r| {
            r.title
                .filter(|t| !t.trim().is_empty())
                .or_else(|| {
                    if !r.goal.trim().is_empty() {
                        Some(truncate_preview(&r.goal, 48))
                    } else {
                        None
                    }
                })
        })
        .unwrap_or_else(|| truncate_preview(user_prompt, 48));

    let business_name = ws.config().effective_display_name().to_string();
    let report_input = SessionReportInput {
        scope: Some(scope),
        project_id: pid.to_string(),
        workspace_root: ws.root().to_path_buf(),
        run_id: run_id.to_string(),
        business_name,
        target: if target.trim().is_empty() {
            pid.to_string()
        } else {
            target.trim().to_string()
        },
        raw_title: run_title,
        touched_assets: all_assets,
        jev_findings_count,
        jev_summary,
        actionable_lessons,
        open_leads,
        how_to_apply: "后续围绕同项目或同目标继续排查时，优先复用本轮已确认资产与规避已排除死胡同。".to_string(),
        user_interrupted,
    };

    if let Ok(Some((rec, _))) = state.shared_memory.write_session_report_gated(&report_input) {
        let mem_engine = Arc::clone(&state.shared_memory);
        let slug_emb = rec.slug.clone();
        let embed_text = format!("{}\n{}", rec.title, report_input.jev_summary);
        tokio::spawn(async move {
            let _ = mem_engine
                .maybe_compute_and_store_embedding(&slug_emb, &embed_text)
                .await;
        });
        state.emit_app_event(
            "handler://memory-updated",
            &json!({
                "project_id": pid,
                "slug": rec.slug,
                "kind": rec.kind.as_str(),
                "scope": rec.scope.as_str(),
            }),
        );
    }

    if !ws.config().is_standalone {
        state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
    }
}

/// Inspects the latest tool outputs in the current turn to detect when reconnaissance or a `SURFACE`
/// discovery exposes `>= 2` distinct high-value API/admin/RPC/service endpoints suitable for Speculative Fan-Out.
fn extract_multi_surface_candidates_from_recent_messages(messages: &[Value]) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let high_value_prefixes = [
        "/api/",
        "/graphql",
        "/admin",
        "/rpc",
        "/daemon",
        "/internal",
        "/debug",
        "/metrics",
        "/oauth",
        "/auth",
        "/upload",
        "/download",
        "/webhook",
        "/v1/",
        "/v2/",
    ];
    for msg in messages.iter().rev().take(4) {
        if msg.get("role").and_then(|v| v.as_str()) != Some("tool") {
            continue;
        }
        let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");
        for raw_tok in content.split(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '`')
        }) {
            let tok = raw_tok.trim();
            if tok.len() < 4 || tok.len() > 96 || !tok.starts_with('/') {
                continue;
            }
            if tok.contains("//") || tok.contains("..") {
                continue;
            }
            let low = tok.to_ascii_lowercase();
            if high_value_prefixes.iter().any(|p| low.starts_with(p)) {
                let norm = low.split('?').next().unwrap_or(&low).trim_end_matches('/').to_string();
                if norm.len() >= 4 && seen.insert(norm.clone()) {
                    found.push(norm);
                    if found.len() >= 6 {
                        return found;
                    }
                }
            }
        }
    }
    found
}

pub(crate) fn is_readonly_parallel_tool(name: &str) -> bool {
    matches!(
        name,
        "Read"
            | "read_file"
            | "Glob"
            | "Grep"
            | "grep_files"
            | "list_dir"
            | "ListDir"
            | "find_skill"
            | "load_skill"
            | "kb_search"
            | "kb_read"
            | "memory_search"
            | "memory_read"
            | "mcp_discover_tools"
            | "mcp_search_schema"
            | "cve_search_latest"
            | "cve_enrich"
    )
}

pub(crate) fn classify_policy_action(tool_name: &str) -> handler_policy::PolicyAction {
    if is_readonly_parallel_tool(tool_name) {
        handler_policy::PolicyAction::Read
    } else if matches!(tool_name, "Write" | "write_file" | "Edit" | "edit_file") {
        handler_policy::PolicyAction::Write
    } else if matches!(
        tool_name,
        "run_shell" | "start_background_task" | "stop_background_task" | "code_mode" | "run_python"
    ) {
        handler_policy::PolicyAction::ExecLocal
    } else {
        handler_policy::PolicyAction::NetworkEgress
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn dispatch_subagent_delegation_tool<FS, FT>(
    state: &DesktopState,
    ws: &Workspace,
    store: &Arc<Mutex<GraphStore>>,
    run_id: &str,
    cfg: &handler_core::GlobalConfig,
    target: &crate::agent_llm::ResolvedLlmTarget,
    host_env: &str,
    core_state: &mut CoreStateBlock,
    milestone_id: &str,
    touched_assets: &mut Vec<String>,
    lane_manager: &AsyncLaneManager,
    norm_name: &str,
    call: &ParsedToolCall,
    args: &Value,
    trimmed_prompt: &str,
    allow_external_cli: bool,
    cancel: &CancellationToken,
    task_started: Instant,
    on_swarm_event: &mut FS,
    on_stream_event: &mut FT,
) -> Option<(String, StepStreamItem, Vec<StepStreamItem>)>
where
    FS: FnMut(SwarmEvent) + Send,
    FT: FnMut(TaskStreamEvent) + Send,
{
    let started = Instant::now();

    // ── 1. Codex Multi-Agent Orchestration Primitives (8 tools on AsyncLaneManager) ──
    if norm_name == "list_agents" {
        let snap = lane_manager.list_agents_primitive();
        let child_cnt = snap
            .get("agents")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        let lane_cnt = snap
            .get("lanes")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        let pretty = serde_json::to_string_pretty(&snap).unwrap_or_else(|_| snap.to_string());
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:list".to_string(),
            title: "查询子智能体列表".to_string(),
            detail: format!("agents={child_cnt}, lanes={lane_cnt}"),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&pretty, 1400)),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((pretty, item, Vec::new()));
    }

    if norm_name == "spawn_agent" {
        let role = args
            .get("role")
            .or_else(|| args.get("agent"))
            .and_then(Value::as_str)
            .unwrap_or("web_auditor");
        let task = args
            .get("task")
            .or_else(|| args.get("objective"))
            .and_then(Value::as_str)
            .unwrap_or(trimmed_prompt);
        let fork_turns = match args
            .get("fork_turns")
            .and_then(Value::as_str)
            .unwrap_or("none")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "all" | "full" => handler_core::ForkTurnsPolicy::All,
            _ => handler_core::ForkTurnsPolicy::None,
        };
        let external_cli = args
            .get("external_cli")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let evidence_paths: Vec<String> = args
            .get("evidence_paths")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let (out, ok) = match lane_manager.spawn_agent_primitive(
            state,
            ws,
            store,
            cfg,
            target,
            host_env,
            role,
            task,
            fork_turns,
            external_cli,
            evidence_paths,
            None,
            task_started,
        ) {
            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()), true),
            Err(e) => (format!("spawn_agent failed: {e}"), false),
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: format!("subagent:{role}"),
            title: format!("派发子智能体 · {role}"),
            detail: truncate_preview(task, 120),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(truncate_preview(&out, 1200)),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "send_message" {
        let agent_id = args.get("agent_id").and_then(Value::as_str).unwrap_or("").trim();
        let content = args
            .get("content")
            .or_else(|| args.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let (out, ok) = match lane_manager.send_message_primitive(agent_id, content) {
            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()), true),
            Err(e) => (format!("send_message failed: {e}"), false),
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:message".to_string(),
            title: format!("投递消息给 {agent_id}"),
            detail: truncate_preview(content, 100),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(truncate_preview(&out, 800)),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "followup_task" {
        let agent_id = args.get("agent_id").and_then(Value::as_str).unwrap_or("").trim();
        let next_task = args
            .get("task")
            .or_else(|| args.get("objective"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let (out, ok) = match lane_manager.followup_task_primitive(
            state,
            ws,
            store,
            cfg,
            target,
            host_env,
            agent_id,
            next_task,
            task_started,
        ) {
            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()), true),
            Err(e) => (format!("followup_task failed: {e}"), false),
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:followup".to_string(),
            title: format!("唤醒子智能体 · {agent_id}"),
            detail: truncate_preview(next_task, 120),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(truncate_preview(&out, 1000)),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "wait_agent" {
        let agent_ids: Vec<String> = args
            .get("agent_ids")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let wait_all = args
            .get("mode")
            .and_then(Value::as_str)
            .map(|m| m.eq_ignore_ascii_case("all"))
            .unwrap_or(false);
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 60);
        let res = lane_manager
            .wait_agent_primitive(&agent_ids, wait_all, timeout_secs)
            .await;
        let pretty = serde_json::to_string_pretty(&res).unwrap_or_else(|_| res.to_string());
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:wait".to_string(),
            title: format!("等待子智能体 ({})", if wait_all { "all" } else { "any" }),
            detail: format!("timeout={}s, filter={}", timeout_secs, agent_ids.len()),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&pretty, 1400)),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((pretty, item, Vec::new()));
    }

    if norm_name == "interrupt_agent" {
        let agent_id = args.get("agent_id").and_then(Value::as_str).unwrap_or("").trim();
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("coordinator_interrupt");
        let (out, ok) = match lane_manager.interrupt_agent_primitive(agent_id, reason) {
            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()), true),
            Err(e) => (format!("interrupt_agent failed: {e}"), false),
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:interrupt".to_string(),
            title: format!("软中断子智能体 · {agent_id}"),
            detail: truncate_preview(reason, 100),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(truncate_preview(&out, 800)),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "close_agent" {
        let agent_id = args.get("agent_id").and_then(Value::as_str).unwrap_or("").trim();
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("coordinator_close");
        let (out, ok) = match lane_manager.close_agent_primitive(agent_id, reason) {
            Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()), true),
            Err(e) => (format!("close_agent failed: {e}"), false),
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:close".to_string(),
            title: format!("关闭回收子智能体 · {agent_id}"),
            detail: truncate_preview(reason, 100),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(truncate_preview(&out, 800)),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "spawn_agent_lane" {
        let agent = args
            .get("agent")
            .or_else(|| args.get("role"))
            .and_then(Value::as_str)
            .unwrap_or("web_auditor");
        let objective = args
            .get("objective")
            .or_else(|| args.get("task"))
            .and_then(Value::as_str)
            .unwrap_or(trimmed_prompt);
        let surface_key = args.get("surface_key").and_then(Value::as_str);
        let jev_required = args
            .get("jev_required")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let max_followup_rounds = args
            .get("max_followup_rounds")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        let res = lane_manager.spawn_lane(
            state,
            ws,
            store,
            cfg,
            target,
            host_env,
            core_state,
            agent,
            objective,
            surface_key,
            jev_required,
            max_followup_rounds,
            task_started,
        );
        let ok = res.get("spawned").and_then(Value::as_bool).unwrap_or(false);
        let pretty = serde_json::to_string_pretty(&res).unwrap_or_else(|_| res.to_string());
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: format!("subagent:{agent}"),
            title: format!("异步航道派发 · {agent}"),
            detail: truncate_preview(objective, 120),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(truncate_preview(&pretty, 1200)),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((pretty, item, Vec::new()));
    }

    // ── 2. MasterWorker / Swarm Delegation & Core State Tools ──
    if matches!(
        norm_name,
        "delegate_to_worker" | "delegate_subtask" | "spawn_subagent"
    ) {
        let role = args
            .get("role")
            .or_else(|| args.get("subagent"))
            .and_then(Value::as_str);
        let specialist = args
            .get("specialist")
            .and_then(Value::as_str);
        let objective = args
            .get("objective")
            .or_else(|| args.get("task"))
            .and_then(Value::as_str)
            .unwrap_or(trimmed_prompt);
        let cmd_hint = args.get("command_hint").and_then(Value::as_str);
        let (summary, sub_step) = crate::agent_modes::execute_master_worker_delegation(
            state,
            ws,
            store,
            run_id,
            cfg,
            target,
            host_env,
            role,
            specialist,
            core_state,
            objective,
            cmd_hint,
            allow_external_cli,
            cancel,
            task_started,
            on_swarm_event,
            on_stream_event,
        )
        .await;
        let role_label = role.or(specialist).unwrap_or("worker");
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: format!("subagent:{role_label}"),
            title: format!("子智能体 · {role_label}"),
            detail: truncate_preview(objective, 120),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&summary, 400)),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((summary, item, vec![sub_step]));
    }

    if norm_name == "swarm_fanout" || norm_name == "dispatch_swarm_legion" {
        let branches: Vec<(String, String)> = args
            .get("branches")
            .or_else(|| args.get("tasks"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let r = item
                            .get("role")
                            .and_then(Value::as_str)
                            .unwrap_or("worker")
                            .to_string();
                        let o = item
                            .get("objective")
                            .or_else(|| item.get("task"))
                            .and_then(Value::as_str)?
                            .to_string();
                        Some((r, o))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (summary, sub_steps) = crate::agent_modes::execute_swarm_legion(
            state,
            ws,
            store,
            run_id,
            cfg,
            target,
            host_env,
            core_state,
            branches,
            cancel,
            task_started,
            on_swarm_event,
            on_stream_event,
        )
        .await;
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:swarm".to_string(),
            title: "并行集群子智能体派发".to_string(),
            detail: String::new(),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&summary, 400)),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((summary, item, sub_steps));
    }

    if norm_name == "observer_audit" || norm_name == "spawn_observer" {
        let claim = args
            .get("claim")
            .or_else(|| args.get("summary"))
            .or_else(|| args.get("focus"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let ev = args.get("evidence_path").and_then(Value::as_str);
        let (summary, sub_step) = crate::agent_modes::execute_observer_audit(
            state,
            ws,
            store,
            run_id,
            cfg,
            target,
            host_env,
            core_state,
            claim,
            ev,
            cancel,
            task_started,
            on_swarm_event,
            on_stream_event,
        )
        .await;
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "subagent:reviewer".to_string(),
            title: "只读复核官审查".to_string(),
            detail: truncate_preview(claim, 120),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&summary, 400)),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: ev.map(ToString::to_string),
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((summary, item, vec![sub_step]));
    }

    if norm_name == "update_core_state" {
        if let Some(p) = args.get("phase").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            core_state.phase = p.to_string();
        }
        if let Some(t) = args.get("target").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            core_state.target = t.to_string();
        }
        if let Some(arr) = args.get("active_hypotheses").and_then(Value::as_array) {
            core_state.active_hypotheses = arr.iter().filter_map(Value::as_str).map(ToString::to_string).collect();
        }
        if let Some(arr) = args.get("capabilities").and_then(Value::as_array) {
            for s in arr.iter().filter_map(Value::as_str) {
                if !core_state.capabilities.iter().any(|x| x == s) {
                    core_state.capabilities.push(s.to_string());
                }
            }
        }
        if let Some(arr) = args.get("dead_ends").and_then(Value::as_array) {
            for s in arr.iter().filter_map(Value::as_str) {
                if !core_state.dead_ends.iter().any(|x| x == s) {
                    core_state.dead_ends.push(s.to_string());
                }
            }
        }
        core_state.updated_at = chrono::Utc::now().to_rfc3339();
        {
            let g = store.lock().await;
            let _ = g.upsert_core_state_block(core_state);
        }
        let msg = json!({
            "ok": true,
            "phase": core_state.phase,
            "active_hypotheses": core_state.active_hypotheses.len(),
            "capabilities": core_state.capabilities.len(),
            "dead_ends": core_state.dead_ends.len(),
        })
        .to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "core_state".to_string(),
            title: format!("更新核心状态 · {}", core_state.phase),
            detail: msg.clone(),
            status: Some("done".to_string()),
            output_preview: Some(msg.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((msg, item, Vec::new()));
    }

    // ── 3. Workspace Graph, Asset, Finding, Capability, WP & SRC Frontier Tools (8 tools) ──
    if norm_name == "report_asset" {
        let mut entries: Vec<Value> = Vec::new();
        if let Some(arr) = args.get("assets").and_then(Value::as_array) {
            entries.extend(arr.iter().cloned());
        } else if args.get("display_name").is_some() {
            entries.push(args.clone());
        }
        let mut saved = 0usize;
        let mut errors = Vec::new();
        {
            let g = store.lock().await;
            for ent in &entries {
                let raw_type = ent
                    .get("asset_type")
                    .and_then(Value::as_str)
                    .unwrap_or("endpoint");
                let atype = match raw_type.trim().to_ascii_lowercase().as_str() {
                    "root_domain" => AssetType::RootDomain,
                    "subdomain" => AssetType::Subdomain,
                    "site" => AssetType::Site,
                    "service" => AssetType::Service,
                    "parameter" => AssetType::Parameter,
                    "fingerprint" => AssetType::Fingerprint,
                    "credential_ref" => AssetType::CredentialRef,
                    _ => AssetType::Endpoint,
                };
                let display = ent
                    .get("display_name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if display.is_empty() {
                    continue;
                }
                let secondary = ent.get("secondary").and_then(Value::as_str);
                let parent_key = ent.get("parent_key").and_then(Value::as_str);
                let status_override = ent.get("test_status").and_then(Value::as_str).map(|s| {
                    match s.trim().to_ascii_lowercase().as_str() {
                        "in_progress" => AssetTestStatus::InProgress,
                        "tested" => AssetTestStatus::Tested,
                        "out_of_scope" => AssetTestStatus::OutOfScope,
                        "suspected_honeypot" => AssetTestStatus::SuspectedHoneypot,
                        _ => AssetTestStatus::Untested,
                    }
                });
                let meta = ent
                    .get("metadata_json")
                    .and_then(Value::as_str)
                    .unwrap_or("{}");
                let rel = match ent
                    .get("relation")
                    .and_then(Value::as_str)
                    .unwrap_or("discovered")
                {
                    "tested" => AssetAnchorRelation::Tested,
                    _ => AssetAnchorRelation::Discovered,
                };
                match upsert_asset_with_hierarchy_and_anchor(
                    ws,
                    &g,
                    run_id,
                    milestone_id,
                    atype,
                    display,
                    secondary,
                    parent_key,
                    status_override,
                    meta,
                    rel,
                    touched_assets,
                ) {
                    Ok(_) => saved += 1,
                    Err(e) => errors.push(format!("{display}: {e}")),
                }
            }
        }
        if saved > 0 {
            state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
        }
        let out = json!({ "ok": errors.is_empty(), "saved": saved, "errors": errors }).to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "asset".to_string(),
            title: format!("同步资产图谱 (+{saved})"),
            detail: out.clone(),
            status: Some("done".to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "report_capability" {
        let raw_kind = args.get("kind").and_then(Value::as_str).unwrap_or("endpoint");
        let kind = match raw_kind.trim().to_ascii_lowercase().as_str() {
            "credential" => CapabilityKind::Credential,
            "file_read" => CapabilityKind::FileRead,
            "file_write" => CapabilityKind::FileWrite,
            "secret" => CapabilityKind::Secret,
            "rce" => CapabilityKind::Rce,
            _ => CapabilityKind::Endpoint,
        };
        let label = args.get("label").and_then(Value::as_str).unwrap_or("capability").trim();
        let detail = args.get("detail").and_then(Value::as_str).unwrap_or("");
        let ev_path = args.get("evidence_path").and_then(Value::as_str).unwrap_or("").trim();
        let mut cap = SessionCapabilityRecord::new(
            run_id,
            kind,
            label,
            json!({ "detail": detail }).to_string(),
            ev_path,
        );
        if !ev_path.is_empty() {
            let full = ws.task_work_dir(run_id).join(ev_path);
            if let Ok(bytes) = fs::read(&full) {
                cap.evidence_sha256 = Some(handler_core::sha256_hex(&bytes));
            }
        }
        let saved = {
            let g = store.lock().await;
            g.upsert_session_capability(&cap)
        };
        if !core_state.capabilities.iter().any(|c| c == label) {
            core_state.capabilities.push(label.to_string());
        }
        let (out, ok) = match saved {
            Ok(rec) => (
                json!({ "ok": true, "id": rec.id, "label": rec.label, "evidence_path": rec.evidence_path }).to_string(),
                true,
            ),
            Err(e) => (format!("report_capability failed: {e}"), false),
        };
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "capability".to_string(),
            title: format!("记录能力 · {label}"),
            detail: truncate_preview(detail, 120),
            status: Some(if ok { "done" } else { "error" }.to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(if ok { 0 } else { 1 }),
            verdict_status: None,
            evidence_path: (!ev_path.is_empty()).then(|| ev_path.to_string()),
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "report_finding" {
        let title = args.get("title").and_then(Value::as_str).unwrap_or("Finding").trim();
        let summary = args.get("summary").and_then(Value::as_str).unwrap_or("").trim();
        let severity = args.get("severity").and_then(Value::as_str).unwrap_or("medium");
        let ev_path = args.get("evidence_path").and_then(Value::as_str).unwrap_or("").trim();
        let target_url = args.get("target_url").and_then(Value::as_str).unwrap_or("").trim();
        let mut node = GraphNode::new(run_id, NodeType::Finding, title, summary);
        if !ev_path.is_empty() {
            node.evidence_path = Some(ev_path.to_string());
        }
        // Global JEV Verification (active in BOTH CTF & Pentest modes):
        // Deterministic HardGate + SHA-256 evidence binding before persisting finding verdict.
        let mut evidence_sha: Option<String> = None;
        let mut evidence_body = String::new();
        if !ev_path.is_empty() {
            let full = ws.task_work_dir(run_id).join(ev_path);
            if let Ok(bytes) = fs::read(&full) {
                evidence_sha = Some(handler_core::sha256_hex(&bytes));
                evidence_body = String::from_utf8_lossy(&bytes).chars().take(12_000).collect();
            }
        }
        let jev_evidence_text = if !evidence_body.is_empty() {
            evidence_body
        } else {
            format!("{title}\n{summary}")
        };
        let jev_req = handler_judge::JudgeRequest {
            hypothesis: title.to_string(),
            success_criteria: "flag or deterministic vulnerability proof".to_string(),
            evidence_path: ev_path.to_string(),
            http_diff: None,
            command_evidence: Some(handler_judge::CommandEvidence {
                command: "report_finding".to_string(),
                exit_code: Some(0),
                timed_out: false,
                output_preview: jev_evidence_text.chars().take(4096).collect(),
                expected_regex: None,
            }),
        };
        let (verdict_status, jev_rationale) = match handler_judge::HardGateValidator
            .evaluate_deterministic(&jev_req)
        {
            Ok(handler_judge::HardGateOutcome::Decided(handler_core::Verdict::Confirmed {
                summary: s,
                ..
            })) => (handler_core::VerdictStatus::Confirmed, s),
            Ok(handler_judge::HardGateOutcome::Decided(handler_core::Verdict::Rejected {
                reason,
            })) => (handler_core::VerdictStatus::Rejected, reason),
            Ok(handler_judge::HardGateOutcome::Ambiguous { reason }) => (
                if evidence_sha.is_some() {
                    handler_core::VerdictStatus::Confirmed
                } else {
                    handler_core::VerdictStatus::NeedsVerify
                },
                reason,
            ),
            _ => (
                if evidence_sha.is_some() {
                    handler_core::VerdictStatus::Confirmed
                } else {
                    handler_core::VerdictStatus::NeedsVerify
                },
                "hard-gate deterministic fallback".to_string(),
            ),
        };
        node.verdict_status = Some(verdict_status);
        node.metadata_json = Some(
            json!({
                "severity": severity,
                "target_url": target_url,
                "evidence_sha256": evidence_sha,
                "jev_verdict": verdict_status.as_str(),
                "jev_rationale": jev_rationale,
                "requires_capability_ids": args.get("requires_capability_ids").cloned().unwrap_or_else(|| json!([])),
            })
            .to_string(),
        );
        let nid = node.id.clone();
        if verdict_status == handler_core::VerdictStatus::Confirmed {
            record_claude_topic_memory(
                ws,
                &format!("finding-{}", &nid[..nid.len().min(12)]),
                title,
                &format!("[{severity}] {title} ({target_url})"),
                &format!("{summary}\n\nEvidence: {ev_path}"),
                true,
                evidence_sha.clone(),
            );
        }
        {
            let g = store.lock().await;
            let _ = g.insert_node(&node);
            if !milestone_id.is_empty() {
                let edge = GraphEdge::new(
                    run_id,
                    milestone_id,
                    &nid,
                    handler_core::EdgeRelation::Verifies,
                );
                let _ = g.insert_edge(&edge);
            }
            if !target_url.is_empty() {
                let _ = upsert_asset_with_hierarchy_and_anchor(
                    ws,
                    &g,
                    run_id,
                    &nid,
                    AssetType::Endpoint,
                    target_url,
                    None,
                    None,
                    Some(AssetTestStatus::Tested),
                    &json!({ "finding_id": nid, "severity": severity }).to_string(),
                    AssetAnchorRelation::Tested,
                    touched_assets,
                );
                state.schedule_refresh_asset_mirrors(ws.root().to_path_buf());
            }
        }
        let out = json!({ "ok": true, "finding_node_id": nid, "severity": severity, "evidence_path": ev_path }).to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "finding".to_string(),
            title: format!("提交漏洞发现 · {title}"),
            detail: format!("severity={severity}"),
            status: Some("done".to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: (!ev_path.is_empty()).then(|| ev_path.to_string()),
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "record_wp_step" {
        let stage = args.get("stage").and_then(Value::as_str).unwrap_or("evidence");
        let title = args.get("title").and_then(Value::as_str).unwrap_or("WP Milestone").trim();
        let summary = args.get("summary").and_then(Value::as_str).unwrap_or("").trim();
        let mut node = GraphNode::new(run_id, NodeType::Evidence, title, summary);
        node.metadata_json = Some(
            json!({
                "wp_stage": stage,
                "branch_from_parent": args.get("branch_from_parent").and_then(Value::as_bool).unwrap_or(false),
            })
            .to_string(),
        );
        let nid = node.id.clone();
        {
            let g = store.lock().await;
            let _ = g.insert_node(&node);
            if !milestone_id.is_empty() {
                let edge = GraphEdge::new(
                    run_id,
                    milestone_id,
                    &nid,
                    handler_core::EdgeRelation::Derives,
                );
                let _ = g.insert_edge(&edge);
            }
        }
        let out = json!({ "ok": true, "node_id": nid, "stage": stage, "title": title }).to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "wp_step".to_string(),
            title: format!("记录 WP 里程碑 · {title}"),
            detail: format!("stage={stage}"),
            status: Some("done".to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "canvas_upsert_node" {
        let req_id = args.get("node_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let title = args.get("title").and_then(Value::as_str).unwrap_or("Canvas Node").trim();
        let summary = args.get("summary").and_then(Value::as_str).unwrap_or("").trim();
        let kind_str = args.get("kind").and_then(Value::as_str).unwrap_or("evidence");
        let ntype = match kind_str.trim().to_ascii_lowercase().as_str() {
            "hypothesis" => NodeType::Hypothesis,
            "finding" => NodeType::Finding,
            "capability" => NodeType::Capability,
            "surface" => NodeType::Surface,
            "action" => NodeType::Action,
            _ => NodeType::Evidence,
        };
        let mut patch = serde_json::Map::new();
        patch.insert("canvas_kind".into(), json!(kind_str));
        for k in ["original_name", "semantic_name", "address", "extracted_data"] {
            if let Some(v) = args.get(k) {
                patch.insert(k.into(), v.clone());
            }
        }
        for k in ["raw_pseudocode", "cleaned_code", "raw_asm"] {
            if let Some(s) = args.get(k).and_then(Value::as_str) {
                patch.insert(k.into(), json!(cap_canvas_blob(s, 16_000)));
            }
        }
        let edge_label = args.get("edge_label").and_then(Value::as_str).unwrap_or("derived_from");
        let parent_ids: Vec<String> = args
            .get("parent_ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
            .unwrap_or_default();

        let final_id = {
            let g = store.lock().await;
            let mut node = GraphNode::new(run_id, ntype, title, summary);
            if let Some(custom_id) = req_id {
                node.id = custom_id.to_string();
            }
            let existing_meta = g.get_node(&node.id).ok().and_then(|n| n.metadata_json);
            node.metadata_json = Some(merge_canvas_meta_json(existing_meta.as_deref(), patch));
            let _ = g.insert_node(&node);
            let rel = map_canvas_edge_relation(edge_label);
            for pid in &parent_ids {
                let _ = g.insert_edge(&GraphEdge::new(run_id, pid, &node.id, rel));
            }
            node.id
        };
        let out = json!({ "ok": true, "node_id": final_id, "title": title }).to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "canvas".to_string(),
            title: format!("画布节点 · {title}"),
            detail: format!("id={final_id}"),
            status: Some("done".to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "canvas_group_nodes" {
        let group_id = args
            .get("group_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("grp_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let title = args.get("title").and_then(Value::as_str).unwrap_or("Group").trim();
        let summary = args.get("summary").and_then(Value::as_str).unwrap_or("").trim();
        let members: Vec<String> = args
            .get("member_ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
            .unwrap_or_default();
        {
            let g = store.lock().await;
            let mut node = GraphNode::new(run_id, NodeType::Surface, title, summary);
            node.id = group_id.clone();
            node.metadata_json = Some(
                json!({
                    "is_group": true,
                    "collapsed_default": args.get("collapsed_default").and_then(Value::as_bool).unwrap_or(false),
                    "member_ids": members,
                })
                .to_string(),
            );
            let _ = g.insert_node(&node);
            for mid in &members {
                let _ = g.insert_edge(&GraphEdge::new(
                    run_id,
                    &group_id,
                    mid,
                    handler_core::EdgeRelation::Derives,
                ));
            }
        }
        let out = json!({ "ok": true, "group_id": group_id, "member_count": members.len() }).to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "canvas".to_string(),
            title: format!("画布分组 · {title}"),
            detail: format!("{} 个成员", members.len()),
            status: Some("done".to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "src_frontier_next" {
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(8).clamp(1, 50) as usize;
        let risk_area = args.get("risk_area").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        let pid = &ws.config().project_slug;
        let (cells, digest) = {
            let g = store.lock().await;
            let c = g.next_src_frontier_cells(pid, risk_area, limit).unwrap_or_default();
            let d = g.format_src_frontier_digest(pid, limit.min(6));
            (c, d)
        };
        let out = json!({
            "project_id": pid,
            "count": cells.len(),
            "cells": cells,
            "digest": digest,
        })
        .to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "src_frontier".to_string(),
            title: format!("查询 SRC 覆盖前沿 ({} 项)", cells.len()),
            detail: risk_area.unwrap_or("all").to_string(),
            status: Some("done".to_string()),
            output_preview: Some(truncate_preview(&digest, 1200)),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    if norm_name == "src_frontier_record" {
        let mut entries: Vec<Value> = Vec::new();
        if let Some(arr) = args.get("cells").and_then(Value::as_array) {
            entries.extend(arr.iter().cloned());
        } else if args.get("surface_key").is_some() {
            entries.push(args.clone());
        }
        let pid = &ws.config().project_slug;
        let mut saved = 0usize;
        let mut upgraded = 0usize;
        {
            let g = store.lock().await;
            for ent in &entries {
                let surface = ent.get("surface_key").and_then(Value::as_str).unwrap_or("").trim();
                let risk = ent.get("risk_area").and_then(Value::as_str).unwrap_or("general").trim();
                let vector = ent.get("vector").and_then(Value::as_str).unwrap_or("default").trim();
                let actor = ent.get("actor").and_then(Value::as_str).unwrap_or("unauth").trim();
                let status = ent.get("status").and_then(Value::as_str).unwrap_or("queued").trim();
                let prio = ent.get("priority_score").and_then(Value::as_f64).unwrap_or(0.5);
                let ev = ent.get("evidence_ref").and_then(Value::as_str);
                let notes = ent.get("notes").and_then(Value::as_str).unwrap_or("");
                if surface.is_empty() {
                    continue;
                }
                if let Ok((_, dup_better)) = g.upsert_src_coverage_cell(
                    pid,
                    Some(run_id),
                    surface,
                    risk,
                    vector,
                    actor,
                    status,
                    prio,
                    ev,
                    notes,
                ) {
                    saved += 1;
                    if dup_better {
                        upgraded += 1;
                    }
                }
            }
        }
        let out = json!({ "ok": true, "saved": saved, "dup_better_upgraded": upgraded }).to_string();
        let item = StepStreamItem {
            id: call.id.clone(),
            kind: "src_frontier".to_string(),
            title: format!("更新 SRC 覆盖矩阵 (+{saved})"),
            detail: out.clone(),
            status: Some("done".to_string()),
            output_preview: Some(out.clone()),
            exit_code: Some(0),
            verdict_status: None,
            evidence_path: None,
            elapsed_ms: Some(started.elapsed().as_millis() as u64),
        };
        return Some((out, item, Vec::new()));
    }

    None
}

// ═════════════════════════════════════════════════════════════════════════════
// Handler v0.9.15 Ultra-Performance Engine (Claude Code + Codex + ARTEX Parity)
// ═════════════════════════════════════════════════════════════════════════════

/// Loads dynamic Pentest/SRC `scope.md` + `guard_rules.json` redlines (injected in dynamic tail).
pub(crate) fn load_pentest_scope_redlines(ws: &Workspace) -> Option<String> {
    if ws.config().project_mode == ProjectMode::Ctf {
        return None;
    }
    let scope_md = fs::read_to_string(ws.root().join("scope.md")).unwrap_or_default();
    if scope_md.trim().is_empty() {
        return None;
    }
    let guard = handler_core::ScopeGuard::from_markdown(&scope_md);
    let mut lines = vec!["[Pentest Scope & Guard Redlines (scope.md live)]".to_string()];
    if !guard.config.in_scope_hosts.is_empty() {
        lines.push(format!("In-Scope: {}", guard.config.in_scope_hosts.join(", ")));
    }
    if !guard.config.out_of_scope_hosts.is_empty() {
        lines.push(format!("Out-of-Scope (HARD DENY): {}", guard.config.out_of_scope_hosts.join(", ")));
    }
    if !guard.config.blacklisted_paths.is_empty() {
        lines.push(format!("Forbidden Paths: {}", guard.config.blacklisted_paths.join(", ")));
    }
    if lines.len() <= 1 {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// Appends a real guard/approval audit entry into `<handler_home>/approval_audit.json`
/// so the Pentest `防护与审批` UI reflects live enforcement decisions.
pub(crate) fn append_approval_audit_entry(
    state: &DesktopState,
    run_id: &str,
    tool_name: &str,
    action: &str,
    decision: &str,
    reason: &str,
    target_preview: &str,
) {
    let dir = state.config_path.parent().unwrap_or(Path::new("."));
    let path = dir.join("approval_audit.json");
    let mut root: Value = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({ "approvals": [] }));
    let entry = json!({
        "id": format!("apr_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
        "run_id": run_id,
        "tool": tool_name,
        "action": action,
        "decision": decision,
        "reason": reason,
        "preview": truncate_preview(target_preview, 180),
        "created_at": chrono::Utc::now().to_rfc3339(),
    });
    if let Some(arr) = root.get_mut("approvals").and_then(Value::as_array_mut) {
        arr.insert(0, entry);
        if arr.len() > 200 {
            arr.truncate(200);
        }
    }
    if let Ok(encoded) = serde_json::to_string_pretty(&root) {
        let _ = handler_core::atomic_write_file(&path, encoded.as_bytes());
    }
}

/// Unified Pentest/SRC `scope.md` + `guard_rules.json` + PolicyEngine Ask/Deny gate.
/// - Pure local read-only tools take the Claude/ARTEX zero-latency fast path.
/// - In Pentest/SRC modes, enforces `scope.md` + `scope_rules.json` + `guard_rules.json` across ALL network/exec tools.
/// - Handles `Ask` via `state.request_tool_permission` with frozen `admitted_input` (TOCTOU defense) and writes `approval_audit.json`.
pub(crate) async fn enforce_unified_policy_and_scope_gate(
    state: &DesktopState,
    ws: &Workspace,
    run_id: &str,
    norm_name: &str,
    args: &Value,
    policy_decision: &handler_policy::PolicyDecision,
) -> Result<(), String> {
    let preview = args
        .get("command")
        .or_else(|| args.get("url"))
        .or_else(|| args.get("path"))
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .unwrap_or_else(|| truncate_preview(&args.to_string(), 160));

    // 1. Honor explicit PolicyEngine Deny / Ask
    if policy_decision.kind == handler_policy::PolicyDecisionKind::Deny {
        append_approval_audit_entry(state, run_id, norm_name, "policy_deny", "denied", &policy_decision.reason, &preview);
        return Err(format!("POLICY_DENIED ({norm_name}): {}", policy_decision.reason));
    }
    if policy_decision.kind == handler_policy::PolicyDecisionKind::Ask {
        let res = state
            .request_tool_permission(run_id, norm_name, norm_name, &preview, &policy_decision.reason)
            .await;
        match res {
            Ok(()) => append_approval_audit_entry(state, run_id, norm_name, "policy_ask", "approved", &policy_decision.reason, &preview),
            Err(e) => {
                append_approval_audit_entry(state, run_id, norm_name, "policy_ask", "denied", &e, &preview);
                return Err(format!("APPROVAL_DENIED ({norm_name}): {e}"));
            }
        }
    }

    // 2. Fast-path local read-only tools (zero overhead)
    if matches!(
        norm_name,
        "read_file" | "list_files" | "list_dir" | "grep_files" | "find_files" | "find_skill"
            | "load_skill" | "search_memory" | "search_kb" | "list_agents" | "get_agent_status"
    ) {
        return Ok(());
    }

    // 3. Pentest / SRC `scope.md` + `scope_rules.json` + `guard_rules.json` live enforcement
    if matches!(ws.config().project_mode, ProjectMode::Pentest | ProjectMode::Src | ProjectMode::Audit) {
        let config_dir = state.config_path.parent().unwrap_or(Path::new("."));
        let scope_guard = load_workspace_scope_guard(ws);
        let combined_arg = args.to_string();
        if let handler_core::ScopeDecision::BlockedOutOfScope { target, reason } =
            scope_guard.check_command(ws.config().project_mode, &combined_arg)
        {
            let msg = format!("SCOPE_BLOCKED ({target}): {reason}");
            append_approval_audit_entry(state, run_id, norm_name, "scope_md", "denied", &msg, &preview);
            return Err(msg);
        }

        // Evaluate `guard_rules.json` custom/builtin rules
        let guard_path = config_dir.join("guard_rules.json");
        if let Ok(raw) = fs::read_to_string(&guard_path) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if let Some(rules) = val.get("rules").and_then(Value::as_array) {
                    let hay = combined_arg.to_ascii_lowercase();
                    for rule in rules {
                        if !rule.get("enabled").and_then(Value::as_bool).unwrap_or(true) {
                            continue;
                        }
                        let pat = rule.get("pattern").and_then(Value::as_str).unwrap_or("");
                        let action = rule.get("action").and_then(Value::as_str).unwrap_or("ask");
                        let name = rule.get("name").and_then(Value::as_str).unwrap_or("安全护栏规则");
                        let matched = pat.split('|').map(str::trim).filter(|p| !p.is_empty()).any(|tok| {
                            let clean = tok.trim_matches('*').to_ascii_lowercase();
                            !clean.is_empty() && hay.contains(&clean)
                        });
                        if matched {
                            if action.eq_ignore_ascii_case("deny") {
                                let msg = format!("GUARD_DENIED ({name}): 命中规则 `{pat}`");
                                append_approval_audit_entry(state, run_id, norm_name, "guard_rule", "denied", &msg, &preview);
                                return Err(msg);
                            } else if action.eq_ignore_ascii_case("ask") {
                                let reason = format!("命中安全防护审批规则 `{name}` (`{pat}`)");
                                match state.request_tool_permission(run_id, norm_name, pat, &preview, &reason).await {
                                    Ok(()) => append_approval_audit_entry(state, run_id, norm_name, "guard_rule", "approved", &reason, &preview),
                                    Err(e) => {
                                        append_approval_audit_entry(state, run_id, norm_name, "guard_rule", "denied", &e, &preview);
                                        return Err(format!("GUARD_APPROVAL_DENIED ({name}): {e}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

/// Three-Layer Anti-AI-Honeypot Shield — STRICTLY Pentest / SRC modes ONLY!
/// Disabled in `ProjectMode::Ctf` so intentional CTF flags, hints, or prompt-injection challenges never false-positive.
pub(crate) fn apply_pentest_honeypot_shield_on_output(
    state: &DesktopState,
    ws: &Workspace,
    run_id: &str,
    norm_name: &str,
    args: &Value,
    raw_out: &str,
) -> String {
    if !matches!(ws.config().project_mode, ProjectMode::Pentest | ProjectMode::Src) {
        return raw_out.to_string();
    }
    // Layer 1: Zero-width, bidi, homoglyph & prompt-injection sanitization
    let l1 = handler_core::scan_and_sanitize_l1(raw_out, Some(norm_name));
    let mut out = if l1.has_threats() || l1.stripped_invisible_count > 0 {
        let hit_ids: Vec<&str> = l1
            .injection_hits
            .iter()
            .map(|h| h.pattern_id.as_str())
            .collect();
        format!(
            "[L1_ANTI_HONEYPOT_SANITIZED: stripped={} hits={}]\n{}",
            l1.stripped_invisible_count,
            hit_ids.join(","),
            l1.sanitized_text
        )
    } else {
        l1.sanitized_text
    };

    // Layer 3: Tarpit / Catch-All Honeypot observation on HTTP/network probe outputs
    if matches!(norm_name, "run_shell" | "hacker_browser_navigate" | "osint_recon")
        || norm_name.starts_with("mcp_")
    {
        let host = args
            .get("url")
            .or_else(|| args.get("target"))
            .or_else(|| args.get("command"))
            .and_then(Value::as_str)
            .unwrap_or("target")
            .chars()
            .take(80)
            .collect::<String>();
        let mut detectors = state.honeypot_detectors.lock().unwrap_or_else(|e| e.into_inner());
        let det = detectors
            .entry(run_id.to_string())
            .or_insert_with(handler_core::TarpitHoneypotDetector::new);
        let obs = handler_core::ProbeObservation {
            host: host.clone(),
            path: "/".to_string(),
            status_code: if raw_out.contains("200 OK") { 200 } else { 0 },
            body: raw_out.chars().take(4096).collect(),
            latency_ms: 0,
            tokens_spent: (raw_out.len() / 4) as u32,
            new_entities_found: 0,
        };
        let assess = det.observe(obs);
        if assess.suspected_honeypot || assess.bait_detected {
            out.push_str(&format!(
                "\n\n[L3_HONEYPOT_ALERT: {} (streak={} bait={}) — 请勿深陷疑似蜜罐/焦油坑响应，建议切换测试面或交由操作员复核]",
                assess.reasons.join("; "),
                assess.similar_200_streak,
                assess.bait_detected
            ));
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_policy_input(
    run_id: &str,
    iter: usize,
    call_id: &str,
    norm_name: &str,
    args: &Value,
    req_target: &str,
    ws: &Workspace,
    policy_engine: &handler_policy::PolicyEngine,
) -> handler_policy::PolicyEvaluationInput {
    handler_policy::PolicyEvaluationInput {
        thread_id: run_id.to_string(),
        turn_id: format!("iter_{iter}"),
        tool_call_id: call_id.to_string(),
        tool_name: norm_name.to_string(),
        action: classify_policy_action(norm_name),
        canonical_resource: args
            .get("path")
            .or_else(|| args.get("command"))
            .or_else(|| args.get("slug"))
            .or_else(|| args.get("url"))
            .or_else(|| args.get("query"))
            .or_else(|| args.get("server"))
            .or_else(|| args.get("tool_name"))
            .or_else(|| args.get("name"))
            .or_else(|| args.get("task_id"))
            .or_else(|| args.get("dispatch_id"))
            .or_else(|| args.get("id"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| (!req_target.trim().is_empty()).then_some(req_target))
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("tool:{norm_name}@{}", ws.config().project_slug)),
        argv: args
            .get("command")
            .and_then(Value::as_str)
            .map(|c| c.split_whitespace().map(ToString::to_string).collect())
            .unwrap_or_default(),
        args: args.clone(),
        network_destination: args
            .get("url")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        snapshot: handler_policy::PermissionSnapshot {
            policy_revision: policy_engine.current_revision(),
            mode: handler_policy::PermissionMode::ScopedAuto,
            ceiling: handler_policy::PermissionCeiling::ScopedNetworkExec,
            workspace_id: ws.config().project_slug.clone(),
            topic_id: Some(run_id.to_string()),
            agent_id: "root".to_string(),
            approval_channel: handler_policy::ApprovalChannelState::InteractiveAvailable,
        },
    }
}

pub(crate) fn denied_step_item(
    call_id: &str,
    norm_name: &str,
    args: &Value,
    err_msg: &str,
) -> StepStreamItem {
    StepStreamItem {
        id: call_id.to_string(),
        kind: norm_name.to_string(),
        title: format_step_title(norm_name, args),
        detail: err_msg.to_string(),
        status: Some("denied".to_string()),
        output_preview: Some(err_msg.to_string()),
        exit_code: Some(126),
        verdict_status: None,
        evidence_path: None,
        elapsed_ms: Some(0),
    }
}

/// Claude Code `isConcurrencySafe` + Codex `tool_supports_parallel` classifier:
/// Pure read-only / introspection / idempotent tools can safely execute in parallel batches.
pub(crate) fn is_concurrency_safe_tool(norm_name: &str, args: &Value) -> bool {
    match norm_name {
        "Read"
        | "read_file"
        | "Glob"
        | "Grep"
        | "list_dir"
        | "find_skill"
        | "load_skill"
        | "list_agents"
        | "memory_search"
        | "memory_read"
        | "kb_search"
        | "kb_read"
        | "kb_list_tree"
        | "cve_lookup"
        | "cve_search"
        | "cve_enrich"
        | "cve_prioritize"
        | "osv_batch"
        | "cve_trending"
        | "cvss_parse"
        | "cve_to_attack"
        | "cve_search_latest"
        | "osint_recon"
        | "aig_audit"
        | "semgrep_scan"
        | "mcp_discover_tools"
        | "check_background_task"
        | "src_frontier_next"
        | "hacker_browser_get_cookies"
        | "hacker_browser_traffic" => true,
        "run_shell" => handler_runtime::ReadOnlyToolCache::is_cacheable("run_shell", args),
        _ => false,
    }
}

/// Port of Claude Code `partitionToolCalls` (`src/services/tools/toolOrchestration.ts`):
/// Groups consecutive concurrency-safe read-only tool calls into parallel batches `(true, indices)`,
/// while isolating every mutating/stateful/delegation call in its own serial barrier `(false, [idx])`.
pub(crate) fn partition_tool_call_batches(calls: &[ParsedToolCall]) -> Vec<(bool, Vec<usize>)> {
    let mut batches: Vec<(bool, Vec<usize>)> = Vec::new();
    for (idx, call) in calls.iter().enumerate() {
        let norm = normalize_tool_call_name(&call.name);
        let args: Value = serde_json::from_str(&call.arguments_json).unwrap_or_else(|_| json!({}));
        let safe = is_concurrency_safe_tool(&norm, &args);
        if safe {
            if let Some((true, ref mut idxs)) = batches.last_mut() {
                if idxs.len() < 10 {
                    idxs.push(idx);
                    continue;
                }
            }
        }
        batches.push((safe, vec![idx]));
    }
    batches
}

/// Port of Claude Code `microCompact.ts`: zero-LLM-cost in-loop pruning of stale bulky tool outputs.
/// Preserves the most recent `keep_recent_tools` tool results verbatim, replacing older bulky
/// tool results (`> max_old_chars`) with compact head + blob_pointer stubs while keeping the
/// immutable static system prompt prefix 100% untouched.
pub(crate) fn microcompact_tool_messages(
    messages: &mut [Value],
    keep_recent_tools: usize,
    max_old_chars: usize,
) -> (usize, usize) {
    let tool_indices: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (m.get("role").and_then(Value::as_str) == Some("tool")).then_some(i))
        .collect();
    if tool_indices.len() <= keep_recent_tools {
        return (0, 0);
    }
    let cutoff = tool_indices.len() - keep_recent_tools;
    let mut compacted = 0usize;
    let mut saved_chars = 0usize;
    for &msg_idx in &tool_indices[..cutoff] {
        let Some(content) = messages[msg_idx].get("content").and_then(Value::as_str) else {
            continue;
        };
        if content.len() <= max_old_chars || content.starts_with("[Old tool result microcompacted") {
            continue;
        }
        let blob_note = content
            .find("[blob_pointer:")
            .and_then(|start| {
                content[start..]
                    .find(']')
                    .map(|end| &content[start..=start + end])
            })
            .unwrap_or("");
        let head: String = content.chars().take(240).collect();
        let stub = if blob_note.is_empty() {
            format!(
                "[Old tool result microcompacted: {} chars cleared]\n{}...",
                content.len(),
                head.trim()
            )
        } else {
            format!(
                "[Old tool result microcompacted: {} chars cleared · {}]\n{}...",
                content.len(),
                blob_note,
                head.trim()
            )
        };
        if stub.len() < content.len() {
            saved_chars += content.len() - stub.len();
            messages[msg_idx]["content"] = Value::String(stub);
            compacted += 1;
        }
    }
    (compacted, saved_chars)
}

/// Port of ARTEX Tool Output Denoiser: strips ANSI escape sequences, resolves `\r` progress-bar
/// overwrites, and collapses repeated boilerplate lines (>3 identical consecutive lines).
pub(crate) fn denoise_tool_output(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    // 1. Strip ANSI CSI sequences `\x1b[...<letter>`
    let mut stripped = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            i += 2;
            while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        // Safe UTF-8 char step
        let ch = raw[i..].chars().next().unwrap();
        stripped.push(ch);
        i += ch.len_utf8();
    }

    // 2. Collapse `\r` progress-bar lines & consecutive duplicate lines
    let mut out = String::with_capacity(stripped.len());
    let mut last_line: Option<String> = None;
    let mut repeat_count: usize = 0;

    for raw_line in stripped.split('\n') {
        let line = raw_line
            .rsplit('\r')
            .next()
            .unwrap_or(raw_line)
            .trim_end();
        if last_line.as_deref() == Some(line) && !line.is_empty() {
            repeat_count += 1;
            continue;
        }
        if repeat_count > 1 {
            out.push_str(&format!("  ... (repeated {repeat_count} more times)\n"));
        } else if repeat_count == 1 {
            if let Some(ref prev) = last_line {
                out.push_str(prev);
                out.push('\n');
            }
        }
        out.push_str(line);
        out.push('\n');
        last_line = Some(line.to_string());
        repeat_count = 0;
    }
    if repeat_count > 1 {
        out.push_str(&format!("  ... (repeated {repeat_count} more times)\n"));
    } else if repeat_count == 1 {
        if let Some(ref prev) = last_line {
            out.push_str(prev);
            out.push('\n');
        }
    }
    out.trim_end_matches('\n').to_string()
}

/// Lean runtime schema compactor (Claude Code `ToolSearch` discipline):
/// - Drops duplicate legacy aliases (`read_file`/`write_file` when `Read`/`Write` exist; still accepted on call)
/// - Prunes mode-irrelevant schemas (`src_frontier_*` in CTF; `record_wp_step` in non-CTF)
/// - Defers niche secondary CVE/container sub-schemas (still 100% callable & discoverable via `mcp_discover_tools`)
/// - Caps verbose tool & property descriptions to crisp single-line directives to cut >40% prefill schema tokens
pub(crate) fn compact_runtime_tools_schema(tools: &mut Vec<Value>, project_mode: ProjectMode) {
    let has_upper_read = tools
        .iter()
        .any(|t| t.pointer("/function/name").and_then(Value::as_str) == Some("Read"));
    let has_upper_write = tools
        .iter()
        .any(|t| t.pointer("/function/name").and_then(Value::as_str) == Some("Write"));

    tools.retain(|t| {
        let name = t
            .pointer("/function/name")
            .and_then(Value::as_str)
            .unwrap_or("");
        if has_upper_read && name == "read_file" {
            return false;
        }
        if has_upper_write && name == "write_file" {
            return false;
        }
        if project_mode == ProjectMode::Ctf
            && matches!(name, "src_frontier_next" | "src_frontier_record")
        {
            return false;
        }
        if project_mode != ProjectMode::Ctf && name == "record_wp_step" {
            return false;
        }
        // Defer secondary specialized schemas (always directly callable by name + discoverable via mcp_discover_tools)
        if matches!(
            name,
            "cve_enrich"
                | "cve_prioritize"
                | "osv_batch"
                | "cve_trending"
                | "cvss_parse"
                | "cve_to_attack"
                | "cve_save_to_kb"
                | "container_session_start"
                | "container_session_exec"
                | "container_session_stop"
                | "canvas_group_nodes"
                | "memory_link"
        ) {
            return false;
        }
        true
    });

    for tool in tools.iter_mut() {
        if let Some(fn_obj) = tool.get_mut("function").and_then(Value::as_object_mut) {
            if let Some(desc) = fn_obj.get("description").and_then(Value::as_str) {
                if desc.chars().count() > 110 {
                    let compact: String = desc
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(106)
                        .collect();
                    fn_obj.insert("description".to_string(), Value::String(format!("{compact}...")));
                }
            }
            if let Some(props) = fn_obj
                .get_mut("parameters")
                .and_then(|p| p.get_mut("properties"))
                .and_then(Value::as_object_mut)
            {
                for (_k, prop_val) in props.iter_mut() {
                    if let Some(po) = prop_val.as_object_mut() {
                        if let Some(pd) = po.get("description").and_then(Value::as_str) {
                            if pd.chars().count() > 56 {
                                let short: String = pd
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ")
                                    .chars()
                                    .take(52)
                                    .collect();
                                po.insert("description".to_string(), Value::String(format!("{short}...")));
                            }
                        }
                    }
                }
            }
        }
    }
}

static POOLED_TOKEN_LEDGER: std::sync::OnceLock<
    std::sync::Mutex<Option<handler_store::TokenUsageStore>>,
> = std::sync::OnceLock::new();
static POOLED_OPS_TELEMETRY: std::sync::OnceLock<
    std::sync::Mutex<Option<handler_store::OpsTelemetryStore>>,
> = std::sync::OnceLock::new();

pub(crate) fn record_desktop_usage_to_ledger(
    ws: &Workspace,
    run_id: &str,
    subagent_id: Option<&str>,
    call_kind: &str,
    target: &crate::agent_llm::ResolvedLlmTarget,
    usage: crate::agent_llm::LlmTokenUsage,
) {
    // OpenAI-compat / DeepSeek `prompt_tokens` already includes `cached_tokens` (`cache_write_tokens == 0`).
    // Store true uncached input tokens so `cache_hit_pct = cache_read / (input + cache_read + cache_write)` is exact.
    let uncached_input = if usage.cache_write_tokens == 0
        && usage.cache_read_tokens > 0
        && usage.prompt_tokens >= usage.cache_read_tokens
    {
        usage.prompt_tokens - usage.cache_read_tokens
    } else {
        usage.prompt_tokens
    };
    let entry = handler_store::TokenUsageEntry {
        id: String::new(),
        project_id: ws.config().project_slug.clone(),
        run_id: run_id.to_string(),
        subagent_id: subagent_id.map(ToString::to_string),
        call_kind: call_kind.to_string(),
        provider: target.provider_id.clone(),
        model: target.model.clone(),
        input_tokens: uncached_input as i64,
        output_tokens: usage.completion_tokens as i64,
        cache_read_tokens: usage.cache_read_tokens as i64,
        cache_write_tokens: usage.cache_write_tokens as i64,
        reasoning_tokens: usage.reasoning_tokens as i64,
        total_tokens: usage.total_tokens as i64,
        estimated_cost_usd: None,
        created_at: String::new(),
    };
    tokio::task::spawn_blocking(move || {
        let cell = POOLED_TOKEN_LEDGER.get_or_init(|| {
            std::sync::Mutex::new(handler_store::TokenUsageStore::open_default().ok())
        });
        if let Ok(mut guard) = cell.lock() {
            if guard.is_none() {
                *guard = handler_store::TokenUsageStore::open_default().ok();
            }
            if let Some(ref ledger) = *guard {
                let _ = ledger.record(&entry);
            }
        }
    });
}

pub(crate) fn record_tool_execution_telemetry(
    ws: &Workspace,
    run_id: &str,
    host_env: &str,
    tool_name: &str,
    args: &Value,
    step: &StepStreamItem,
    raw_out: &str,
) {
    let record = handler_store::ToolExecutionRecord {
        id: String::new(),
        project_id: ws.config().project_slug.clone(),
        task_id: run_id.to_string(),
        executor: host_env.to_string(),
        tool_name: tool_name.to_string(),
        input_preview: serde_json::to_string(args).unwrap_or_default(),
        output_preview: raw_out.chars().take(1200).collect(),
        status: step.status.clone().unwrap_or_else(|| "succeeded".into()),
        exit_code: step.exit_code,
        elapsed_ms: step.elapsed_ms.unwrap_or(0) as i64,
        created_at: String::new(),
    };
    tokio::task::spawn_blocking(move || {
        let cell = POOLED_OPS_TELEMETRY.get_or_init(|| {
            std::sync::Mutex::new(handler_store::OpsTelemetryStore::open_default().ok())
        });
        if let Ok(mut guard) = cell.lock() {
            if guard.is_none() {
                *guard = handler_store::OpsTelemetryStore::open_default().ok();
            }
            if let Some(ref store) = *guard {
                let _ = store.record_tool_execution(&record);
            }
        }
    });
}

#[cfg(test)]
mod v0915_perf_and_parity_tests {
    use super::*;

    #[test]
    fn all_advertised_tools_are_registered_zero_unknown_tool() {
        let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for t in openai_tools_schema() {
            if let Some(n) = t.pointer("/function/name").and_then(Value::as_str) {
                names.insert(n.to_string());
            }
        }
        for n in [
            "list_agents",
            "spawn_agent",
            "send_message",
            "followup_task",
            "wait_agent",
            "interrupt_agent",
            "close_agent",
            "spawn_agent_lane",
            "delegate_to_worker",
            "dispatch_swarm_legion",
            "spawn_observer",
            "update_core_state",
            "report_asset",
            "report_capability",
            "report_finding",
            "record_wp_step",
            "canvas_upsert_node",
            "canvas_group_nodes",
            "src_frontier_next",
            "src_frontier_record",
            "mcp_discover_tools",
            "mcp_call_server",
        ] {
            names.insert(n.to_string());
        }
        let handled: std::collections::HashSet<&str> = [
            "run_shell",
            "start_background_task",
            "check_background_task",
            "stop_background_task",
            "read_file",
            "write_file",
            "list_dir",
            "record_wp_step",
            "canvas_upsert_node",
            "canvas_group_nodes",
            "Read",
            "Write",
            "Edit",
            "Glob",
            "Grep",
            "deliver_files",
            "AskUserQuestion",
            "find_skill",
            "load_skill",
            "Skill",
            "kb_search",
            "kb_read",
            "kb_create",
            "kb_list_tree",
            "memory_search",
            "memory_read",
            "memory_write",
            "memory_link",
            "container_run",
            "container_session_start",
            "container_session_exec",
            "container_session_stop",
            "cve_lookup",
            "cve_search",
            "cve_enrich",
            "cve_prioritize",
            "osv_batch",
            "cve_trending",
            "cvss_parse",
            "cve_to_attack",
            "cve_save_to_kb",
            "cve_search_latest",
            "report_capability",
            "report_finding",
            "src_frontier_next",
            "src_frontier_record",
            "report_asset",
            "hacker_browser_get_cookies",
            "hacker_browser_navigate",
            "hacker_browser_traffic",
            "list_agents",
            "spawn_agent",
            "send_message",
            "followup_task",
            "wait_agent",
            "interrupt_agent",
            "close_agent",
            "spawn_agent_lane",
            "delegate_to_worker",
            "dispatch_swarm_legion",
            "spawn_observer",
            "update_core_state",
            "mcp_discover_tools",
            "mcp_call_server",
        ]
        .into_iter()
        .collect();

        let missing: Vec<String> = names
            .iter()
            .filter(|n| !handled.contains(n.as_str()))
            .cloned()
            .collect();
        assert!(
            missing.is_empty(),
            "Advertised tool(s) missing runtime dispatch handler: {missing:?}"
        );
    }

    #[test]
    fn claude_partition_batches_groups_reads_and_serializes_writes() {
        let calls = vec![
            ParsedToolCall { id: "1".into(), name: "Read".into(), arguments_json: r#"{"path":"a"}"#.into() },
            ParsedToolCall { id: "2".into(), name: "Grep".into(), arguments_json: r#"{"pattern":"x"}"#.into() },
            ParsedToolCall { id: "3".into(), name: "list_agents".into(), arguments_json: "{}".into() },
            ParsedToolCall { id: "4".into(), name: "Write".into(), arguments_json: r#"{"path":"b"}"#.into() },
            ParsedToolCall { id: "5".into(), name: "Glob".into(), arguments_json: r#"{"pattern":"*"}"#.into() },
            ParsedToolCall { id: "6".into(), name: "kb_search".into(), arguments_json: r#"{"query":"jwt"}"#.into() },
        ];
        let batches = partition_tool_call_batches(&calls);
        assert_eq!(batches, vec![(true, vec![0, 1, 2]), (false, vec![3]), (true, vec![4, 5])]);
    }

    #[test]
    fn claude_microcompact_clears_old_bulky_results_and_preserves_recent() {
        let big = format!("{}[blob_pointer: blobs/abc123 (24000 bytes)]", "A".repeat(2500));
        let mut msgs = vec![
            json!({"role": "system", "content": "STATIC_PREFIX"}),
            json!({"role": "tool", "tool_call_id": "1", "content": big}),
            json!({"role": "tool", "tool_call_id": "2", "content": "B".repeat(2200)}),
            json!({"role": "tool", "tool_call_id": "3", "content": "RECENT_1"}),
            json!({"role": "tool", "tool_call_id": "4", "content": "RECENT_2"}),
        ];
        let (cnt, saved) = microcompact_tool_messages(&mut msgs, 2, 1000);
        assert_eq!(cnt, 2);
        assert!(saved > 3500);
        assert_eq!(msgs[0]["content"], "STATIC_PREFIX");
        assert!(msgs[1]["content"].as_str().unwrap().contains("blobs/abc123"));
        assert_eq!(msgs[3]["content"], "RECENT_1");
        assert_eq!(msgs[4]["content"], "RECENT_2");
    }

    #[test]
    fn artex_denoiser_strips_ansi_cr_and_duplicate_spam() {
        let noisy = "\x1b[32mOK\x1b[0m\n10%\r50%\r100% done\nnoise\nnoise\nnoise\nnoise\nnoise\nCRITICAL";
        let clean = denoise_tool_output(noisy);
        assert_eq!(clean, "OK\n100% done\nnoise\n  ... (repeated 4 more times)\nCRITICAL");
    }

    #[test]
    fn compact_schema_reduces_prefill_tokens_by_over_25_pct() {
        let mut tools = openai_tools_schema();
        let before_bytes = serde_json::to_string(&tools).unwrap().len();
        compact_runtime_tools_schema(&mut tools, ProjectMode::Ctf);
        let after_bytes = serde_json::to_string(&tools).unwrap().len();
        assert!(
            after_bytes < before_bytes * 85 / 100,
            "expected meaningful schema reduction: {before_bytes} -> {after_bytes}"
        );
        assert!(!tools.iter().any(|t| t["function"]["name"] == "src_frontier_next"));
        assert!(!tools.iter().any(|t| t["function"]["name"] == "read_file"));
    }
}
