import React, { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  ExternalLink,
  FileText,
  Fingerprint,
  Hash,
  Info,
  Lock,
  Navigation,
  Plus,
  Save,
  Scale,
  ShieldAlert,
  Sparkles,
  Trash2,
  Unlock,
  X,
} from "lucide-react";
import { CapsuleSelect } from "../CapsuleSelect";
import type {
  AssetTestStatus,
  BusinessTier,
  HoneypotActionKind,
  HttpSnapshotRecord,
  TrafficEvidenceRecord,
  TrafficPairDto,
  VulnSeverity,
} from "../../types/handler";
import {
  ASSET_TYPE_LABELS,
  BUSINESS_TIER_META,
  SEVERITY_META,
  buildUpdatedMetadataJson,
  type EnrichedAssetNode,
  type NormalizedVulnFinding,
} from "./graphHelpers";

type InspectorTab = "details" | "vulns" | "timeline";

interface AssetInspectorPaneProps {
  selected: EnrichedAssetNode | null;
  fallbackTraffic: TrafficEvidenceRecord[];
  activeTrafficPair: TrafficPairDto | null;
  loadingTraffic: boolean;
  savingNode: boolean;
  togglingLock: boolean;
  generatingReport: boolean;
  onToggleManualOverride: (assetId: string, nextLocked: boolean) => Promise<void>;
  onUpdateBusinessTier: (assetId: string, tier: BusinessTier) => Promise<void>;
  onSaveNodeDetails: (payload: {
    assetId: string;
    displayName: string;
    testStatus: AssetTestStatus;
    businessTier: BusinessTier;
    metadataJson: string;
    manualOverride: boolean;
  }) => Promise<void>;
  onDeleteNode: (assetId: string) => Promise<void>;
  onOverrideSeverity: (anchorId: string, severity: VulnSeverity) => Promise<void>;
  onHumanVerifyAnchor?: (anchorId: string, decision: "confirm" | "reject") => Promise<void>;
  onHoneypotAction: (assetId: string, action: HoneypotActionKind) => Promise<void>;
  onGenerateSrcReport: (assetId: string, anchorId?: string | null) => Promise<void>;
  onSelectTraffic: (item: TrafficEvidenceRecord) => Promise<void>;
  onJumpToRun: (runId: string) => void;
  onStatusToast: (msg: string) => void;
}

const TIER_ORDER: BusinessTier[] = ["L0", "L1", "L2", "L3"];

export const AssetInspectorPane: React.FC<AssetInspectorPaneProps> = ({
  selected,
  fallbackTraffic,
  activeTrafficPair,
  loadingTraffic,
  savingNode,
  togglingLock,
  generatingReport,
  onToggleManualOverride,
  onUpdateBusinessTier,
  onSaveNodeDetails,
  onDeleteNode,
  onOverrideSeverity,
  onHumanVerifyAnchor,
  onHoneypotAction,
  onGenerateSrcReport,
  onSelectTraffic,
  onJumpToRun,
  onStatusToast,
}) => {
  const [activeTab, setActiveTab] = useState<InspectorTab>("details");

  // Details tab state
  const [editName, setEditName] = useState("");
  const [editStatus, setEditStatus] = useState<AssetTestStatus>("untested");
  const [editTier, setEditTier] = useState<BusinessTier>("L2");
  const [editFingerprints, setEditFingerprints] = useState<string[]>([]);
  const [newFpInput, setNewFpInput] = useState("");
  const [editNotes, setEditNotes] = useState("");
  const [showRawJson, setShowRawJson] = useState(false);
  const [rawJsonDraft, setRawJsonDraft] = useState("{}");

  // Vulns tab state
  const [selectedFindingAnchorId, setSelectedFindingAnchorId] = useState<string | null>(null);
  const [expandedHttpStepKey, setExpandedHttpStepKey] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // Timeline inline snapshot selection
  const [activeInlineSnap, setActiveInlineSnap] = useState<HttpSnapshotRecord | null>(null);

  // Sync editor state whenever selected node changes
  useEffect(() => {
    if (!selected) return;
    setEditName(selected.node.display_name);
    setEditStatus(selected.node.test_status);
    setEditTier(selected.businessTier);
    setEditFingerprints(selected.meta.fingerprints);
    setEditNotes(selected.meta.notes);
    setRawJsonDraft(selected.node.metadata_json || "{}");
    setNewFpInput("");
    setActiveInlineSnap(null);
    setSelectedFindingAnchorId(selected.vulns[0]?.anchor.id ?? null);
  }, [selected]);

  const copyText = async (id: string, text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      onStatusToast(`已复制 ${label}`);
      setTimeout(() => setCopiedId((cur) => (cur === id ? null : cur)), 1500);
    } catch {
      onStatusToast("复制失败");
    }
  };

  if (!selected) {
    return (
      <div className="h-full flex flex-col items-center justify-center p-6 text-center bg-[var(--bg-rail)]/55 text-xs text-[var(--text-muted)] space-y-2.5">
        <div className="w-11 h-11 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-center">
          <Info className="w-5 h-5 opacity-45" />
        </div>
        <p className="font-medium text-[var(--text-secondary)]">未选中资产节点</p>
        <p className="text-[11px] leading-relaxed max-w-[240px]">
          点击左侧层级树或中间态势网状图中的任意节点，即可查看详情属性、漏洞完整复现步骤与流量时间线。
        </p>
      </div>
    );
  }

  const { node, vulns, anchors, suspectedHoneypot, honeypotReason, inlineSnapshots } = selected;
  const nodeTraffic = selected.traffic.length > 0 ? selected.traffic : fallbackTraffic.slice(0, 20);
  const showingFallbackTraffic = selected.traffic.length === 0 && fallbackTraffic.length > 0;
  const isLocked = Boolean(node.manual_override);

  const handleAddFingerprint = () => {
    const clean = newFpInput.trim();
    if (!clean) return;
    if (!editFingerprints.includes(clean)) {
      setEditFingerprints((prev) => [...prev, clean]);
    }
    setNewFpInput("");
  };

  const handleRemoveFingerprint = (fp: string) => {
    setEditFingerprints((prev) => prev.filter((item) => item !== fp));
  };

  const handleTierClick = async (tier: BusinessTier) => {
    setEditTier(tier);
    await onUpdateBusinessTier(node.id, tier);
  };

  const handleSaveDetails = async () => {
    const metadataJson = showRawJson
      ? rawJsonDraft
      : buildUpdatedMetadataJson(node.metadata_json || "{}", {
          fingerprints: editFingerprints,
          notes: editNotes,
          businessTier: editTier,
        });
    await onSaveNodeDetails({
      assetId: node.id,
      displayName: editName.trim() || node.display_name,
      testStatus: editStatus,
      businessTier: editTier,
      metadataJson,
      manualOverride: isLocked,
    });
  };

  const renderVulnCard = (finding: NormalizedVulnFinding) => {
    const sevMeta = SEVERITY_META[finding.severity] ?? SEVERITY_META.info;
    const isActiveReportTarget = selectedFindingAnchorId === finding.anchor.id;

    return (
      <div
        key={finding.anchor.id}
        onClick={() => setSelectedFindingAnchorId(finding.anchor.id)}
        className={`p-3.5 rounded-2xl border transition space-y-3 ${
          isActiveReportTarget
            ? "bg-[var(--bg-card)] border-[var(--border-strong)] shadow-sm"
            : "bg-[var(--bg-card)]/70 border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
        }`}
      >
        {/* Finding Header */}
        <div className="space-y-2">
          <div className="flex items-start justify-between gap-2">
            <div className="min-w-0 space-y-1">
              <div className="flex items-center gap-1.5 flex-wrap">
                <span
                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full border text-[10px] font-medium ${sevMeta.cls}`}
                >
                  <ShieldAlert className="w-2.5 h-2.5" />
                  <span>{sevMeta.label}</span>
                </span>
                <span
                  className={`px-2 py-0.5 rounded-full border text-[10px] font-mono ${
                    finding.anchor.relation === "vuln_confirmed"
                      ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/35"
                      : "bg-amber-500/15 text-amber-300 border-amber-500/35"
                  }`}
                >
                  {finding.verdictLabel}
                </span>
              </div>
              <h4 className="text-xs font-semibold text-[var(--text-primary)] leading-snug break-words">
                {finding.title}
              </h4>
            </div>

            <div className="shrink-0" onClick={(e) => e.stopPropagation()}>
              <CapsuleSelect
                size="xs"
                value={finding.severity}
                onChange={(v) => void onOverrideSeverity(finding.anchor.id, v as VulnSeverity)}
                options={[
                  { value: "critical", label: "严重" },
                  { value: "high", label: "高危" },
                  { value: "medium", label: "中危" },
                  { value: "low", label: "低危" },
                  { value: "info", label: "信息" },
                  { value: "ignore", label: "忽略" },
                ]}
              />
            </div>
          </div>

          {finding.verdictSummary && (
            <p className="text-[11px] text-[var(--text-secondary)] leading-relaxed">
              {finding.verdictSummary}
            </p>
          )}

          {/* Human Verification Controls for pending `vuln_verify` findings */}
          {finding.anchor.relation === "vuln_verify" && onHumanVerifyAnchor && (
            <div
              className="flex items-center gap-1.5 pt-1"
              onClick={(e) => e.stopPropagation()}
            >
              <button
                type="button"
                onClick={() => void onHumanVerifyAnchor(finding.anchor.id, "confirm")}
                className="flex-1 inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-full bg-emerald-500/18 border border-emerald-500/45 text-emerald-300 hover:bg-emerald-500/28 text-[11px] font-medium transition"
                title="人工复核通过，晋升为 Human Confirmed 并计入已确认漏洞"
              >
                <CheckCircle2 className="w-3 h-3 shrink-0" />
                <span>Human Confirmed</span>
              </button>
              <button
                type="button"
                onClick={() => void onHumanVerifyAnchor(finding.anchor.id, "reject")}
                className="inline-flex items-center justify-center gap-1 px-2.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-rose-500/45 text-[var(--text-muted)] hover:text-rose-300 text-[11px] font-medium transition"
                title="人工判定误报或忽略，移出漏洞计数"
              >
                <X className="w-3 h-3 shrink-0" />
                <span>驳回</span>
              </button>
            </div>
          )}
        </div>

        {/* Matched SRC Policy Clause Verbatim */}
        <div className="p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] space-y-1">
          <div className="flex items-center gap-1.5 text-[10px] font-semibold text-[var(--text-secondary)]">
            <Scale className="w-3 h-3 text-sky-400 shrink-0" />
            <span>命中 SRC 评分条款原文</span>
          </div>
          <p className="text-[11px] text-[var(--text-primary)] leading-relaxed">
            {finding.policyClauseMatched ||
              `依据项目业务分层（${BUSINESS_TIER_META[selected.businessTier].label}）与 JEV 确定性定级判据评定为「${sevMeta.label}」。`}
          </p>
        </div>

        {/* Navigation Path Highlight */}
        {finding.navigationPath && (
          <div className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] text-[10px]">
            <Navigation className="w-3 h-3 text-emerald-400 shrink-0" />
            <span className="text-[var(--text-muted)] shrink-0">功能导航路径:</span>
            <span className="font-mono text-[var(--text-primary)] truncate">
              {finding.navigationPath}
            </span>
          </div>
        )}

        {/* Full Step-by-Step Repro */}
        <div className="space-y-2">
          <div className="text-[10px] font-semibold uppercase tracking-wide text-[var(--text-muted)]">
            完整分步复现步骤 ({finding.reproSteps.length})
          </div>
          <div className="space-y-2">
            {finding.reproSteps.map((step) => {
              const stepKey = `${finding.anchor.id}_step_${step.step_number}`;
              const hasRawHttp = Boolean(step.http_request || step.http_response);
              const httpExpanded = expandedHttpStepKey[stepKey] ?? step.step_number === 2;

              return (
                <div
                  key={stepKey}
                  className="p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] space-y-1.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className="inline-flex items-center justify-center w-4 h-4 rounded-full bg-[var(--bg-pill-selected)] text-[10px] font-mono font-semibold text-[var(--text-primary)] shrink-0">
                        {step.step_number}
                      </span>
                      <span className="text-[11px] font-medium text-[var(--text-primary)] truncate">
                        {step.title}
                      </span>
                    </div>
                    {hasRawHttp && (
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          setExpandedHttpStepKey((prev) => ({
                            ...prev,
                            [stepKey]: !httpExpanded,
                          }));
                        }}
                        className="inline-flex items-center gap-0.5 text-[10px] text-sky-400 hover:underline shrink-0"
                      >
                        {httpExpanded ? (
                          <ChevronDown className="w-3 h-3" />
                        ) : (
                          <ChevronRight className="w-3 h-3" />
                        )}
                        <span>HTTP 报文</span>
                      </button>
                    )}
                  </div>

                  {step.navigation_path && (
                    <div className="text-[10px] font-mono text-[var(--text-muted)] pl-5 break-all">
                      路径: {step.navigation_path}
                    </div>
                  )}

                  <p className="text-[11px] text-[var(--text-secondary)] pl-5 leading-relaxed break-words">
                    {step.action}
                  </p>

                  {hasRawHttp && httpExpanded && (
                    <div className="pl-5 pt-1 space-y-1.5">
                      {step.http_request && (
                        <div className="space-y-1">
                          <div className="flex items-center justify-between text-[10px]">
                            <span className="font-semibold text-sky-400">Request</span>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                void copyText(
                                  `${stepKey}_req`,
                                  step.http_request || "",
                                  "Request 请求包",
                                );
                              }}
                              className="inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                            >
                              {copiedId === `${stepKey}_req` ? (
                                <Check className="w-2.5 h-2.5 text-emerald-400" />
                              ) : (
                                <Copy className="w-2.5 h-2.5" />
                              )}
                              <span>复制</span>
                            </button>
                          </div>
                          <pre className="p-2 rounded-lg bg-[var(--bg-code-block)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-primary)] max-h-36 overflow-auto whitespace-pre-wrap break-all">
                            {step.http_request}
                          </pre>
                        </div>
                      )}
                      {step.http_response && (
                        <div className="space-y-1">
                          <div className="flex items-center justify-between text-[10px]">
                            <span className="font-semibold text-emerald-400">Response</span>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                void copyText(
                                  `${stepKey}_resp`,
                                  step.http_response || "",
                                  "Response 响应包",
                                );
                              }}
                              className="inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                            >
                              {copiedId === `${stepKey}_resp` ? (
                                <Check className="w-2.5 h-2.5 text-emerald-400" />
                              ) : (
                                <Copy className="w-2.5 h-2.5" />
                              )}
                              <span>复制</span>
                            </button>
                          </div>
                          <pre className="p-2 rounded-lg bg-[var(--bg-code-block)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-primary)] max-h-36 overflow-auto whitespace-pre-wrap break-all">
                            {step.http_response}
                          </pre>
                        </div>
                      )}
                    </div>
                  )}

                  {step.evidence_sha256 && (
                    <div className="pl-5 pt-0.5 flex items-center justify-between gap-2 text-[10px] font-mono text-[var(--text-muted)]">
                      <span className="inline-flex items-center gap-1 truncate">
                        <Hash className="w-2.5 h-2.5 shrink-0" />
                        <span className="truncate">SHA-256: {step.evidence_sha256}</span>
                      </span>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          void copyText(
                            `${stepKey}_sha`,
                            step.evidence_sha256 || "",
                            "证据 SHA-256",
                          );
                        }}
                        className="shrink-0 p-0.5 rounded hover:bg-[var(--bg-pill-hover)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                        title="复制 SHA-256"
                      >
                        {copiedId === `${stepKey}_sha` ? (
                          <Check className="w-2.5 h-2.5 text-emerald-400" />
                        ) : (
                          <Copy className="w-2.5 h-2.5" />
                        )}
                      </button>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>

        {/* Evidence SHA-256 & Run Jump Footer */}
        <div className="pt-1.5 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2 text-[10px]">
          <span className="font-mono text-[var(--text-muted)] truncate">
            {finding.evidenceSha256
              ? `SHA-256: ${finding.evidenceSha256.slice(0, 16)}…`
              : `run: ${finding.anchor.run_id.slice(0, 14)}`}
          </span>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onJumpToRun(finding.anchor.run_id);
            }}
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] border border-[var(--sev-low-border)] hover:opacity-90 shrink-0"
          >
            <span>跳转动机图</span>
            <ExternalLink className="w-2.5 h-2.5" />
          </button>
        </div>
      </div>
    );
  };

  return (
    <div className="h-full flex flex-col min-h-0 bg-[var(--bg-rail)]/55 text-xs">
      {/* Top Explicit Manual Lock / Unlock Control Bar */}
      <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-card)]/75 space-y-2 shrink-0">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-1.5 min-w-0">
            {isLocked ? (
              <Lock className="w-3.5 h-3.5 text-amber-400 shrink-0" />
            ) : (
              <Unlock className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
            )}
            <span className="font-semibold text-[var(--text-primary)] truncate">
              {isLocked ? "人工锁定保护中" : "自动同步模式"}
            </span>
          </div>

          {/* Explicit Capsule Toggle Switch for manual_override = 1 / 0 */}
          <button
            type="button"
            disabled={togglingLock}
            onClick={() => void onToggleManualOverride(node.id, !isLocked)}
            className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full border text-[11px] font-medium transition shrink-0 disabled:opacity-50 ${
              isLocked
                ? "bg-amber-500/18 border-amber-500/50 text-amber-300 hover:bg-amber-500/28"
                : "bg-[var(--bg-canvas)] border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
            title="切换 manual_override = 1 / 0"
          >
            <span
              className={`w-6 h-3.5 rounded-full relative transition-colors inline-flex items-center px-0.5 ${
                isLocked ? "bg-amber-400" : "bg-[var(--border-strong)]"
              }`}
            >
              <span
                className={`w-2.5 h-2.5 rounded-full bg-[var(--bg-canvas)] transition-transform ${
                  isLocked ? "translate-x-2.5" : "translate-x-0"
                }`}
              />
            </span>
            <span>{isLocked ? "人工锁定" : "解锁同步"}</span>
          </button>
        </div>

        <p className="text-[10px] leading-relaxed text-[var(--text-muted)]">
          {isLocked
            ? "已开启 manual_override = 1：自动扫描与 Agent 上报均不可覆写此节点的名称、状态、业务等级与漏洞定级。"
            : "当前 manual_override = 0：允许扫描器与 Agent 自动更新此节点；点击右侧开关可锁定人工修正。"}
        </p>

        {/* Suspected Honeypot Action Banner */}
        {suspectedHoneypot && (
          <div className="p-2.5 rounded-xl bg-amber-500/12 border border-amber-500/45 space-y-2">
            <div className="flex items-start gap-1.5 text-[11px] text-amber-300">
              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
              <div className="min-w-0">
                <div className="font-semibold">疑似 AI 蜜罐 / 焦油坑熔断</div>
                <div className="text-[10px] text-amber-200/80 leading-relaxed">
                  {honeypotReason || "检测到连续高相似 200 OK 或诱饵凭据特征，已暂停该路径自动探测。"}
                </div>
              </div>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => void onHoneypotAction(node.id, "confirm_skip")}
                className="flex-1 px-2.5 py-1 rounded-full bg-amber-500/20 border border-amber-500/50 text-amber-200 hover:bg-amber-500/30 text-[10px] font-medium transition"
              >
                确认跳过
              </button>
              <button
                type="button"
                onClick={() => void onHoneypotAction(node.id, "force_continue")}
                className="flex-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] text-[10px] font-medium transition"
              >
                强制继续
              </button>
            </div>
          </div>
        )}
      </div>

      {/* 3 Structured Tabs Strip */}
      <div className="px-3 pt-2.5 pb-2 border-b border-[var(--border-subtle)] shrink-0">
        <div className="grid grid-cols-3 gap-1 p-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]">
          <button
            type="button"
            onClick={() => setActiveTab("details")}
            className={`py-1 px-2 rounded-full transition truncate ${
              activeTab === "details"
                ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium shadow-xs"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            详情与属性
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("vulns")}
            className={`py-1 px-2 rounded-full transition inline-flex items-center justify-center gap-1 truncate ${
              activeTab === "vulns"
                ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium shadow-xs"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            <span className="truncate">漏洞与复现</span>
            {vulns.length > 0 && (
              <span className="px-1.5 py-0.2 rounded-full bg-[var(--sev-critical-bg)] text-[var(--sev-critical-text)] text-[9px] font-mono">
                {vulns.length}
              </span>
            )}
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("timeline")}
            className={`py-1 px-2 rounded-full transition inline-flex items-center justify-center gap-1 truncate ${
              activeTab === "timeline"
                ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium shadow-xs"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            <span className="truncate">锚点与流量</span>
            {anchors.length + nodeTraffic.length > 0 && (
              <span className="text-[9px] font-mono text-[var(--text-muted)]">
                {anchors.length}
              </span>
            )}
          </button>
        </div>
      </div>

      {/* Tab Content Area */}
      <div className="flex-1 min-h-0 overflow-y-auto p-3.5 space-y-3">
        {/* TAB 1: Details & Attributes */}
        {activeTab === "details" && (
          <div className="space-y-3">
            {/* Identity Header */}
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)]">
                  {ASSET_TYPE_LABELS[node.asset_type] ?? node.asset_type}
                </span>
                <span
                  className={`px-2 py-0.5 rounded-full border text-[10px] font-mono ${BUSINESS_TIER_META[editTier].cls}`}
                >
                  {BUSINESS_TIER_META[editTier].label}
                </span>
              </div>
              <button
                type="button"
                onClick={() => void onDeleteNode(node.id)}
                className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/10 transition"
                title="删除资产节点"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>

            {/* Display Name */}
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                显示名称
              </label>
              <input
                value={editName}
                onChange={(e) => setEditName(e.target.value)}
                className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
              />
            </div>

            {/* Canonical Key */}
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                规范键 (Canonical Key)
              </label>
              <div className="flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
                <span className="flex-1 font-mono text-[10px] text-[var(--text-muted)] truncate">
                  {node.canonical_key}
                </span>
                <button
                  type="button"
                  onClick={() => void copyText("canon_key", node.canonical_key, "规范键")}
                  className="text-[var(--text-muted)] hover:text-[var(--text-primary)] shrink-0"
                  title="复制规范键"
                >
                  {copiedId === "canon_key" ? (
                    <Check className="w-3 h-3 text-emerald-400" />
                  ) : (
                    <Copy className="w-3 h-3" />
                  )}
                </button>
              </div>
            </div>

            {/* Test Status */}
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                测试状态
              </label>
              <CapsuleSelect
                size="xs"
                className="w-full"
                value={editStatus}
                onChange={(v) => setEditStatus(v as AssetTestStatus)}
                options={[
                  { value: "untested", label: "未测 (untested)" },
                  { value: "in_progress", label: "进行中 (in_progress)" },
                  { value: "tested", label: "已测 (tested)" },
                  { value: "out_of_scope", label: "越界屏蔽 (out_of_scope)" },
                  { value: "suspected_honeypot", label: "疑似蜜罐 (suspected_honeypot)" },
                ]}
              />
            </div>

            {/* SRC Business Importance Tier Selector (L0-L3) */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                  SRC 业务重要等级
                </label>
                <span className="text-[10px] text-[var(--text-muted)]">联动 JEV 定级权重</span>
              </div>
              <div className="grid grid-cols-2 gap-1.5">
                {TIER_ORDER.map((tier) => {
                  const meta = BUSINESS_TIER_META[tier];
                  const active = editTier === tier;
                  return (
                    <button
                      key={tier}
                      type="button"
                      onClick={() => void handleTierClick(tier)}
                      className={`p-2 rounded-xl border text-left transition ${
                        active
                          ? meta.cls + " ring-1 ring-current/30"
                          : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)]"
                      }`}
                    >
                      <div className="text-[11px] font-semibold">{meta.label}</div>
                      <div className="text-[9px] opacity-80 truncate mt-0.5">{meta.desc}</div>
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Fingerprint Tags */}
            <div className="space-y-1.5">
              <label className="text-[11px] font-medium text-[var(--text-secondary)] flex items-center gap-1">
                <Fingerprint className="w-3 h-3 text-sky-400" />
                <span>指纹标签</span>
              </label>
              <div className="flex flex-wrap gap-1.5">
                {editFingerprints.length === 0 ? (
                  <span className="text-[10px] text-[var(--text-muted)]">暂无指纹标签</span>
                ) : (
                  editFingerprints.map((fp) => (
                    <span
                      key={fp}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-primary)]"
                    >
                      <span>{fp}</span>
                      <button
                        type="button"
                        onClick={() => handleRemoveFingerprint(fp)}
                        className="text-[var(--text-muted)] hover:text-rose-400"
                        aria-label={`移除指纹 ${fp}`}
                      >
                        <X className="w-2.5 h-2.5" />
                      </button>
                    </span>
                  ))
                )}
              </div>
              <div className="flex items-center gap-1.5">
                <input
                  value={newFpInput}
                  onChange={(e) => setNewFpInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      handleAddFingerprint();
                    }
                  }}
                  placeholder="添加指纹（如 Nginx, SpringBoot, GraphQL）..."
                  className="flex-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] outline-none"
                />
                <button
                  type="button"
                  onClick={handleAddFingerprint}
                  className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  title="添加指纹标签"
                >
                  <Plus className="w-3 h-3" />
                </button>
              </div>
            </div>

            {/* Discovered / URL Query Parameters */}
            {(() => {
              const urlParams: string[] = [...selected.meta.params];
              if (node.display_name.includes("?")) {
                const q = node.display_name.split("?")[1]?.split("#")[0] ?? "";
                for (const seg of q.split("&")) {
                  const k = seg.split("=")[0]?.trim();
                  if (k && !urlParams.includes(k)) urlParams.push(k);
                }
              }
              return (
                <div className="space-y-1.5">
                  <label className="text-[11px] font-medium text-[var(--text-secondary)] flex items-center gap-1">
                    <Hash className="w-3 h-3 text-emerald-400" />
                    <span>关联参数 ({urlParams.length})</span>
                  </label>
                  <div className="flex flex-wrap gap-1.5">
                    {urlParams.length === 0 ? (
                      <span className="text-[10px] text-[var(--text-muted)]">暂无已提取参数</span>
                    ) : (
                      urlParams.map((p) => (
                        <span
                          key={p}
                          className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-primary)]"
                        >
                          {p}
                        </span>
                      ))
                    )}
                  </div>
                </div>
              );
            })()}

            {/* Notes Editor */}
            <div className="space-y-1">
              <label className="text-[11px] font-medium text-[var(--text-secondary)]">
                研究备注
              </label>
              <textarea
                rows={3}
                value={editNotes}
                onChange={(e) => setEditNotes(e.target.value)}
                placeholder="记录鉴权逻辑、账号角色、WAF 特征或待深挖线索..."
                className="w-full px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] leading-relaxed outline-none resize-y"
              />
            </div>

            {/* Optional Raw JSON Toggle */}
            <div className="space-y-1.5">
              <button
                type="button"
                onClick={() => setShowRawJson((v) => !v)}
                className="inline-flex items-center gap-1 text-[10px] text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
              >
                {showRawJson ? (
                  <ChevronDown className="w-3 h-3" />
                ) : (
                  <ChevronRight className="w-3 h-3" />
                )}
                <span>高级元数据 JSON</span>
              </button>
              {showRawJson && (
                <textarea
                  rows={4}
                  value={rawJsonDraft}
                  onChange={(e) => setRawJsonDraft(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl bg-[var(--bg-code-block)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-primary)] outline-none"
                />
              )}
            </div>

            {/* Save Button */}
            <div className="pt-1 flex items-center justify-end">
              <button
                type="button"
                disabled={savingNode}
                onClick={() => void handleSaveDetails()}
                className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold text-[11px] disabled:opacity-50"
              >
                <Save className="w-3.5 h-3.5" />
                <span>{savingNode ? "保存中..." : "保存属性修改"}</span>
              </button>
            </div>
          </div>
        )}

        {/* TAB 2: Vulnerabilities & Full Step-by-Step Repro */}
        {activeTab === "vulns" && (
          <div className="space-y-3">
            {vulns.length === 0 ? (
              <div className="p-6 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-center space-y-2">
                <ShieldAlert className="w-6 h-6 mx-auto text-[var(--text-muted)] opacity-45" />
                <p className="text-xs font-medium text-[var(--text-secondary)]">
                  当前节点暂无 JEV 确认或待核验漏洞
                </p>
                <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                  使用画布底部「以此资产为靶标发起新对话」进行深度验证，JEV 确认后将自动沉淀完整复现步骤与 SRC 条款定级。
                </p>
              </div>
            ) : (
              vulns.map((finding) => renderVulnCard(finding))
            )}
          </div>
        )}

        {/* TAB 3: Anchors & HTTP Traffic Timeline */}
        {activeTab === "timeline" && (
          <div className="space-y-3.5">
            {/* Linked Runs & Motivation Graph Anchors */}
            <div className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
              <div className="font-semibold text-[var(--text-primary)] flex items-center justify-between">
                <span className="flex items-center gap-1.5">
                  <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
                  <span>关联对话与动机图锚点 ({anchors.length})</span>
                </span>
              </div>

              {anchors.length === 0 ? (
                <p className="text-[11px] text-[var(--text-muted)]">
                  尚无子对话触达或动机图锚点记录。
                </p>
              ) : (
                <div className="space-y-1.5">
                  {anchors.map((a) => {
                    const sb = a.severity ? SEVERITY_META[a.severity] : null;
                    return (
                      <div
                        key={a.id}
                        className="p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-2"
                      >
                        <div className="min-w-0 space-y-0.5">
                          <div className="flex items-center gap-1.5">
                            <span className="text-[11px] font-medium text-[var(--text-primary)] truncate">
                              {a.vuln_title || a.relation}
                            </span>
                            {sb && (
                              <span
                                className={`px-1.5 py-0.2 rounded-full border text-[9px] shrink-0 ${sb.cls}`}
                              >
                                {sb.label}
                              </span>
                            )}
                          </div>
                          <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                            run: {a.run_id} · node: {a.graph_node_id}
                          </div>
                        </div>
                        <button
                          type="button"
                          onClick={() => onJumpToRun(a.run_id)}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] border border-[var(--sev-low-border)] text-[10px] shrink-0 hover:opacity-90"
                        >
                          <span>跳转动机图</span>
                          <ExternalLink className="w-2.5 h-2.5" />
                        </button>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Historical HTTP Traffic Snapshots */}
            <div className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                  <Activity className="w-3.5 h-3.5 text-amber-400" />
                  <span>
                    历史 HTTP 流量快照 ({inlineSnapshots.length + nodeTraffic.length})
                  </span>
                </span>
                {showingFallbackTraffic && (
                  <span className="text-[10px] text-[var(--text-muted)]">项目近期流量</span>
                )}
              </div>

              {inlineSnapshots.length === 0 && nodeTraffic.length === 0 ? (
                <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                  暂无关联流量；可通过顶部「批量导入 (Burp XML / HAR)」或 Agent 实测自动沉淀 HTTP 证据快照。
                </p>
              ) : (
                <div className="space-y-1 max-h-52 overflow-y-auto">
                  {inlineSnapshots.map((snap) => (
                    <button
                      key={snap.id}
                      type="button"
                      onClick={() => setActiveInlineSnap(snap)}
                      className={`w-full text-left px-2.5 py-1.5 rounded-xl border font-mono text-[10px] flex items-center gap-2 transition ${
                        activeInlineSnap?.id === snap.id
                          ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)]"
                          : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <span className="px-1.5 py-0.5 rounded bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] shrink-0">
                        {snap.method}
                      </span>
                      <span className="truncate flex-1 text-[var(--text-primary)]">
                        {snap.url}
                      </span>
                      <span className="text-emerald-400 shrink-0">{snap.status_code ?? "-"}</span>
                    </button>
                  ))}

                  {nodeTraffic.map((trf) => (
                    <button
                      key={trf.id}
                      type="button"
                      onClick={() => {
                        setActiveInlineSnap(null);
                        void onSelectTraffic(trf);
                      }}
                      className={`w-full text-left px-2.5 py-1.5 rounded-xl border font-mono text-[10px] flex items-center gap-2 transition ${
                        !activeInlineSnap && activeTrafficPair?.id === trf.id
                          ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)]"
                          : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <span className="px-1.5 py-0.5 rounded bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] shrink-0">
                        {trf.method}
                      </span>
                      <span className="truncate flex-1 text-[var(--text-primary)]">{trf.url}</span>
                      <span className="text-emerald-400 shrink-0">{trf.status_code ?? "-"}</span>
                    </button>
                  ))}
                </div>
              )}

              {loadingTraffic && (
                <div className="text-[11px] text-[var(--text-muted)]">
                  正在读取原始 HTTP 流量快照...
                </div>
              )}

              {(activeInlineSnap || activeTrafficPair) && (
                <div className="space-y-2 pt-2 border-t border-[var(--border-subtle)]">
                  {(() => {
                    const pair = activeInlineSnap
                      ? {
                          sha256: activeInlineSnap.sha256,
                          source: "snapshot",
                          request_raw: activeInlineSnap.request_raw,
                          response_raw: activeInlineSnap.response_raw,
                        }
                      : activeTrafficPair!;
                    return (
                      <>
                        <div className="text-[10px] font-mono text-[var(--text-muted)] flex items-center justify-between gap-2">
                          <span className="truncate">SHA-256: {pair.sha256.slice(0, 20)}…</span>
                          <span className="shrink-0">来源: {pair.source}</span>
                        </div>
                        <div className="space-y-2">
                          <div>
                            <div className="flex items-center justify-between text-[10px] mb-1">
                              <span className="font-semibold text-sky-400">Request</span>
                              <button
                                type="button"
                                onClick={() =>
                                  void copyText("trf_req", pair.request_raw || "", "Request")
                                }
                                className="inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                              >
                                <Copy className="w-2.5 h-2.5" />
                                <span>复制</span>
                              </button>
                            </div>
                            <pre className="p-2.5 rounded-xl bg-[var(--bg-code-block)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-primary)] max-h-40 overflow-auto whitespace-pre-wrap break-all">
                              {pair.request_raw || "(empty)"}
                            </pre>
                          </div>
                          <div>
                            <div className="flex items-center justify-between text-[10px] mb-1">
                              <span className="font-semibold text-emerald-400">Response</span>
                              <button
                                type="button"
                                onClick={() =>
                                  void copyText("trf_resp", pair.response_raw || "", "Response")
                                }
                                className="inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                              >
                                <Copy className="w-2.5 h-2.5" />
                                <span>复制</span>
                              </button>
                            </div>
                            <pre className="p-2.5 rounded-xl bg-[var(--bg-code-block)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-primary)] max-h-40 overflow-auto whitespace-pre-wrap break-all">
                              {pair.response_raw || "(empty)"}
                            </pre>
                          </div>
                        </div>
                      </>
                    );
                  })()}
                </div>
              )}
            </div>
          </div>
        )}
      </div>

      {/* Bottom Sticky Action Footer for Vulns Tab: One-Click SRC Standard Report */}
      {activeTab === "vulns" && (
        <div className="p-3 border-t border-[var(--border-subtle)] bg-[var(--bg-card)]/80 shrink-0">
          <button
            type="button"
            disabled={generatingReport}
            onClick={() => void onGenerateSrcReport(node.id, selectedFindingAnchorId)}
            className="w-full inline-flex items-center justify-center gap-2 px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold text-xs hover:opacity-92 transition disabled:opacity-50"
          >
            {generatingReport ? (
              <>
                <Sparkles className="w-3.5 h-3.5 animate-pulse" />
                <span>正在生成 SRC 标准报告...</span>
              </>
            ) : (
              <>
                <FileText className="w-3.5 h-3.5" />
                <span>一键生成 SRC 标准报告</span>
              </>
            )}
          </button>
        </div>
      )}
    </div>
  );
};
