import React, { useCallback, useEffect, useMemo, useState } from "react";
import { Plus, RefreshCw } from "lucide-react";
import type { AgentProfileDto } from "../api/v080Rpc";
import { v080Rpc } from "../api/v080Rpc";
import { listMcpTemplates } from "../api/bridge";
import type {
  McpServerConfig,
  SecurityToolStatus,
  SkillIndexEntry,
} from "../types/handler";
import {
  AgentDetailDrawer,
  type McpOption,
  type SkillOption,
  type ToolOption,
} from "./agents/AgentDetailDrawer";
import { AgentRoleLogo } from "./agents/AgentRoleLogo";
import { CreateAgentModal } from "./agents/CreateAgentModal";

const BUILTIN_CORE_MCPS: McpOption[] = [
  { id: "kb", name: "知识库 MCP (kb)", transport: "builtin", enabled: true },
  { id: "memory", name: "共享记忆 MCP (memory)", transport: "builtin", enabled: true },
  { id: "cve", name: "CVE / OSV 情报 MCP (cve)", transport: "builtin", enabled: true },
  { id: "docker", name: "Docker 容器 MCP (docker)", transport: "builtin", enabled: true },
  { id: "kali-mcp", name: "Kali 安全工具箱 MCP", transport: "builtin", enabled: true },
  { id: "cyberchef-mcp", name: "CyberChef 编解码密码学 MCP", transport: "builtin", enabled: true },
  { id: "osint-mcp-server", name: "OSINT 侦察 MCP", transport: "builtin", enabled: true },
  { id: "tscanplus-mcp", name: "TscanPlus 测绘扫描 MCP", transport: "stdio" },
  { id: "pd-recon-mcp", name: "ProjectDiscovery 资产测绘 MCP", transport: "stdio" },
  { id: "cyberspace-map-mcp", name: "网络空间测绘 MCP", transport: "stdio" },
  { id: "burp-mcp", name: "Burp Suite MCP", transport: "sse" },
  { id: "caido-mcp", name: "Caido 代理 MCP", transport: "stdio" },
  { id: "yakit-mcp", name: "Yakit 代理流量 MCP", transport: "stdio" },
  { id: "semgrep-mcp", name: "Semgrep 静态审计 MCP", transport: "stdio" },
  { id: "trivy-mcp", name: "Trivy 供应链容器扫描 MCP", transport: "stdio" },
  { id: "aig-mcp-scan", name: "A.I.G AI 安全审计 MCP", transport: "stdio" },
  { id: "cloud-audit-mcp", name: "云原生 / K8s 审计 MCP", transport: "stdio" },
  { id: "ghidra-reva-mcp", name: "Ghidra ReVa 反编译 MCP", transport: "stdio" },
  { id: "re-mcp", name: "逆向工程 MCP (re-mcp)", transport: "stdio" },
  { id: "pwndbg-mcp", name: "Pwndbg 动态调试 MCP", transport: "stdio" },
  { id: "x64dbg-mcp", name: "x64dbg Windows 调试 MCP", transport: "stdio" },
  { id: "jadx-mcp", name: "JADX Android 反编译 MCP", transport: "stdio" },
  { id: "github-mcp", name: "GitHub 源码与 Issue MCP", transport: "stdio" },
  { id: "hexstrike-mcp", name: "HexStrike 自动化工具 MCP", transport: "stdio" },
];

const CORE_RUNTIME_TOOLS: ToolOption[] = [
  { id: "run_shell", label: "run_shell", group: "执行", desc: "在目标主机执行 Shell / Python 脚本" },
  { id: "start_background_task", label: "start_background_task", group: "执行", desc: "后台启动耗时扫描/长任务" },
  { id: "check_background_task", label: "check_background_task", group: "执行", desc: "查询后台任务输出与进度" },
  { id: "stop_background_task", label: "stop_background_task", group: "执行", desc: "终止后台任务" },
  { id: "Read", label: "Read", group: "文件", desc: "读取工作区文件源码与证据" },
  { id: "Write", label: "Write", group: "文件", desc: "写入 PoC 脚本或报告产物" },
  { id: "Edit", label: "Edit", group: "文件", desc: "精准编辑现有脚本或配置" },
  { id: "Glob", label: "Glob", group: "文件", desc: "按通配符检索文件" },
  { id: "Grep", label: "Grep", group: "文件", desc: "全文正则检索源码与日志" },
  { id: "list_dir", label: "list_dir", group: "文件", desc: "列举目录结构" },
  { id: "Skill", label: "Skill", group: "武器库", desc: "动态按需加载武器库技能手册" },
  { id: "mcp_discover_tools", label: "mcp_discover_tools", group: "MCP", desc: "发现已挂载 MCP 服务器全部工具" },
  { id: "mcp_call_server", label: "mcp_call_server", group: "MCP", desc: "调用指定 MCP 服务器工具" },
  { id: "kb_search", label: "kb_search", group: "知识与记忆", desc: "检索三档实战知识库" },
  { id: "kb_read", label: "kb_read", group: "知识与记忆", desc: "读取知识库条目全文" },
  { id: "kb_create", label: "kb_create", group: "知识与记忆", desc: "沉淀新战果到知识库" },
  { id: "memory_search", label: "memory_search", group: "知识与记忆", desc: "FTS5 + 向量 RRF 检索共享记忆" },
  { id: "memory_read", label: "memory_read", group: "知识与记忆", desc: "读取指定共享记忆详情" },
  { id: "memory_write", label: "memory_write", group: "知识与记忆", desc: "写入项目或全局共享记忆" },
  { id: "cve_search_latest", label: "cve_search_latest", group: "安全引擎", desc: "实时检索最新 CVE / PoC" },
  { id: "cve_enrich", label: "cve_enrich", group: "安全引擎", desc: "补全组件版本漏洞详情" },
  { id: "osint_recon", label: "osint_recon", group: "安全引擎", desc: "OSINT 域名/证书/指纹侦察" },
  { id: "aig_audit", label: "aig_audit", group: "安全引擎", desc: "AI 基础设施与提示词安全审计" },
  { id: "semgrep_scan", label: "semgrep_scan", group: "安全引擎", desc: "Semgrep 静态代码规则扫描" },
  { id: "container_run", label: "container_run", group: "Docker 容器", desc: "在 Docker 工具槽位执行命令" },
  { id: "container_session_start", label: "container_session_start", group: "Docker 容器", desc: "启动持久化 Docker 容器会话" },
  { id: "container_session_exec", label: "container_session_exec", group: "Docker 容器", desc: "在 Docker 会话内执行指令" },
  { id: "container_session_stop", label: "container_session_stop", group: "Docker 容器", desc: "停止 Docker 会话" },
  { id: "hacker_browser_get_cookies", label: "hacker_browser_get_cookies", group: "浏览器", desc: "读取内置浏览器登录态 Cookie" },
  { id: "hacker_browser_traffic", label: "hacker_browser_traffic", group: "浏览器", desc: "检索内置浏览器抓包记录" },
  { id: "report_asset", label: "report_asset", group: "态势同步", desc: "上报新发现资产至态势图" },
  { id: "report_capability", label: "report_capability", group: "态势同步", desc: "上报已解锁能力与凭证" },
  { id: "report_finding", label: "report_finding", group: "态势同步", desc: "上报带证据的安全发现" },
];

const FALLBACK_SKILL_OPTIONS: SkillOption[] = [
  { slug: "ad-network-audit", name: "AD 内网域控审计", description: "Active Directory 域控安全审查与 Kerberos 审计" },
  { slug: "ai-app-security", name: "AI 应用安全审计", description: "LLM 提示词注入、工具越权与 Agent 边界评估" },
  { slug: "android-device", name: "Android 真机调试", description: "ADB 设备枚举与移动端运行时分析" },
  { slug: "android-surface", name: "Android 攻击面测绘", description: "APK 组件导出、DeepLink 与权限测绘" },
  { slug: "api-recon", name: "API 深度测绘", description: "OpenAPI/JS 路由提取与参数契约探测" },
  { slug: "api-security", name: "API 业务逻辑与鉴权审计", description: "BOLA/BFLA 越权矩阵与接口业务逻辑测试" },
  { slug: "bbot-recon", name: "BBOT 自动化资产侦察", description: "子域名、端口与外部攻击面自动发现" },
  { slug: "binary-security-review", name: "二进制安全审查", description: "ELF/PE 防护检查与内存缺陷定位" },
  { slug: "cloud-k8s-audit", name: "云原生与 K8s 审计", description: "容器权限、RBAC 与云元数据配置核查" },
  { slug: "codeaudit", name: "白盒源码审计", description: "Sink-to-Source 污点追踪与高危模式审查" },
  { slug: "electron-fuses", name: "Electron Fuses 审查", description: "桌面端 Electron 熔丝与 preload 边界审计" },
  { slug: "finding-evidence", name: "漏洞证据链与 JEV 归档", description: "原始流量、复现步骤与可验证证据封装" },
  { slug: "ghidra", name: "Ghidra 无头反编译", description: "反编译函数交叉引用与符号恢复" },
  { slug: "greybox-source", name: "灰盒源码联合分析", description: "源码审计结合动态流量回放验证" },
  { slug: "gsc-sast", name: "静态安全扫描", description: "自动化规则扫描与代码缺陷初筛" },
  { slug: "homoglyph", name: "Unicode 同形字解析测试", description: "字符归一化与解析差异边界验证" },
  { slug: "nuclei-scan", name: "Nuclei 精准探测", description: "按指纹定向加载模板执行低噪核查" },
  { slug: "patch-diff", name: "安全补丁差分定位", description: "版本 Diff 对比与漏洞修复点还原" },
  { slug: "playwright-cli", name: "Playwright 浏览器联动", description: "带登录态浏览器交互与前端验证" },
  { slug: "rea", name: "逆向工程辅助", description: "多工具协同反汇编与逻辑还原" },
  { slug: "scopesentry", name: "ScopeSentry 企业资产同步", description: "企业范围资产拉取与白名单同步" },
  { slug: "third-party-code-review", name: "第三方组件安全评审", description: "依赖供应链 CVE 与配置风险核查" },
  { slug: "writeup-human-craft", name: "人类级漏洞报告交付", description: "结构化复现报告与脱敏证据交付" },
];

interface AgentsCenterViewProps {
  availableSkills?: SkillIndexEntry[];
  availableMcps?: McpServerConfig[];
  availableSecurityTools?: SecurityToolStatus[];
  availableModels?: string[];
}

export const AgentsCenterView: React.FC<AgentsCenterViewProps> = ({
  availableSkills = [],
  availableMcps = [],
  availableSecurityTools = [],
  availableModels = [],
}) => {
  const [agents, setAgents] = useState<AgentProfileDto[]>([]);
  const [mcpTemplates, setMcpTemplates] = useState<McpServerConfig[]>([]);
  const [filter, setFilter] = useState<"all" | "builtin" | "custom">("all");
  const [selected, setSelected] = useState<AgentProfileDto | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    void listMcpTemplates()
      .then(setMcpTemplates)
      .catch(() => {});
  }, []);

  const mcpOptions = useMemo<McpOption[]>(() => {
    const enabledNames = new Set(availableMcps.map((m) => m.name));
    const seen = new Set<string>();
    const out: McpOption[] = [];
    for (const m of availableMcps) {
      const id = m.name;
      if (!id || seen.has(id)) continue;
      seen.add(id);
      out.push({
        id,
        name: id,
        transport: m.transport || "stdio",
        enabled: true,
      });
    }
    for (const core of BUILTIN_CORE_MCPS) {
      if (!seen.has(core.id)) {
        seen.add(core.id);
        out.push({
          ...core,
          enabled: core.enabled || enabledNames.has(core.id),
        });
      }
    }
    for (const tpl of mcpTemplates) {
      if (!tpl.name || seen.has(tpl.name)) continue;
      seen.add(tpl.name);
      out.push({
        id: tpl.name,
        name: tpl.name,
        transport: tpl.transport || "stdio",
        enabled: enabledNames.has(tpl.name),
      });
    }
    return out;
  }, [availableMcps, mcpTemplates]);

  const toolOptions = useMemo<ToolOption[]>(() => {
    const seen = new Set<string>();
    const out: ToolOption[] = [];
    for (const t of CORE_RUNTIME_TOOLS) {
      seen.add(t.id);
      out.push(t);
    }
    for (const st of availableSecurityTools) {
      if (!st.id || seen.has(st.id)) continue;
      seen.add(st.id);
      out.push({
        id: st.id,
        label: st.name || st.id,
        group: st.category_label || st.category || "武器库工具",
        desc: st.description || "",
        installed: st.installed,
      });
    }
    return out;
  }, [availableSecurityTools]);

  const skillOptions = useMemo<SkillOption[]>(() => {
    if (availableSkills.length === 0) return FALLBACK_SKILL_OPTIONS;
    const seen = new Set<string>();
    const out: SkillOption[] = [];
    for (const s of availableSkills) {
      const slug = s.meta.name;
      if (!slug || seen.has(slug)) continue;
      seen.add(slug);
      out.push({
        slug,
        name: slug,
        category: s.meta.category || undefined,
        description: s.meta.summary || "",
      });
    }
    for (const fb of FALLBACK_SKILL_OPTIONS) {
      if (!seen.has(fb.slug)) out.push(fb);
    }
    return out;
  }, [availableSkills]);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const list = await v080Rpc<AgentProfileDto[]>("agent/list", {});
      setAgents(list);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const visible = useMemo(() => {
    if (filter === "builtin") return agents.filter((a) => a.is_builtin);
    if (filter === "custom") return agents.filter((a) => !a.is_builtin);
    return agents;
  }, [agents, filter]);

  const builtinCount = agents.filter((a) => a.is_builtin).length;
  const customCount = agents.filter((a) => !a.is_builtin).length;

  return (
    <div className="flex-1 h-full flex flex-col overflow-hidden bg-[var(--bg-canvas)]">
      {/* Header matching Video 2 */}
      <div className="px-6 py-5 flex flex-wrap items-start justify-between gap-4">
        <div>
          <h1 className="text-lg font-semibold text-[var(--text-primary)]">智能体</h1>
          <p className="text-xs text-[var(--text-muted)] mt-0.5">
            内置 Agent 的提示词配置，以及添加自定义 Agent 的能力管理
          </p>
        </div>

        <div className="flex items-center gap-2">
          <div className="inline-flex items-center rounded-full bg-[var(--bg-card)] p-0.5 border border-[var(--border-subtle)] text-xs">
            {[
              ["all", `全部 (${agents.length})`],
              ["builtin", `系统内置 (${builtinCount})`],
              ["custom", `自定义 (${customCount})`],
            ].map(([k, lbl]) => (
              <button
                key={k}
                type="button"
                onClick={() => setFilter(k as typeof filter)}
                className={`px-3 py-1 rounded-full transition ${
                  filter === k
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {lbl}
              </button>
            ))}
          </div>

          <button
            type="button"
            onClick={() => void load()}
            className="p-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
            title="刷新"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
          </button>

          <button
            type="button"
            onClick={() => setCreateOpen(true)}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-semibold hover:opacity-90 transition"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>创建智能体</span>
          </button>
        </div>
      </div>

      {/* Section Title + 3-Column Card Grid matching Video 2 */}
      <div className="flex-1 overflow-y-auto px-6 pb-6 space-y-3">
        <div className="text-xs font-semibold text-[var(--text-secondary)]">Agent 清单</div>
        <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3.5">
          {visible.map((agent) => (
            <button
              key={agent.slug}
              type="button"
              onClick={() => setSelected(agent)}
              className="group text-left p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] transition flex flex-col gap-3"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-center gap-2.5 min-w-0">
                  <AgentRoleLogo slug={agent.slug} icon={agent.icon} />
                  <div className="min-w-0">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                        {agent.name}
                      </span>
                      <span className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                        {agent.slug}
                      </span>
                    </div>
                    <div className="flex items-center gap-1.5 mt-0.5">
                      <span
                        className={`text-[10px] px-2 py-0.2 rounded-full ${
                          agent.is_builtin
                            ? "bg-[var(--bg-canvas)] text-[var(--text-muted)]"
                            : "bg-emerald-500/15 text-emerald-300"
                        }`}
                      >
                        {agent.is_builtin ? "系统内置" : "自定义"}
                      </span>
                      {agent.is_modified && (
                        <span className="text-[10px] px-1.5 py-0.2 rounded-full bg-amber-500/15 text-amber-300">
                          已修改 v{agent.current_version}
                        </span>
                      )}
                    </div>
                  </div>
                </div>
              </div>

              <p className="text-[11.5px] text-[var(--text-secondary)] line-clamp-2 leading-relaxed">
                {agent.summary}
              </p>

              <div className="mt-auto pt-2.5 border-t border-[var(--border-subtle)] flex items-center justify-between text-[11px] font-mono text-[var(--text-muted)]">
                <span className="flex items-center gap-3">
                  <span>MCP {agent.mcp_servers.length}</span>
                  <span>技能 {agent.preloaded_skills.length}</span>
                  <span>工具 {agent.allowed_tools.length}</span>
                </span>
                <span className="text-[10px] opacity-70">v{agent.current_version}</span>
              </div>
            </button>
          ))}
        </div>
      </div>

      {selected && (
        <AgentDetailDrawer
          key={selected.slug + ":" + selected.current_version}
          agent={selected}
          skills={skillOptions}
          mcpsList={mcpOptions}
          toolsList={toolOptions}
          availableModels={availableModels}
          onClose={() => setSelected(null)}
          onSaved={(u) => {
            setSelected(u);
            void load();
          }}
          onDeleted={() => {
            setSelected(null);
            void load();
          }}
          onCloned={(c) => {
            setSelected(c);
            void load();
          }}
        />
      )}

      <CreateAgentModal
        open={createOpen}
        skills={skillOptions}
        mcpsList={mcpOptions}
        toolsList={toolOptions}
        onClose={() => setCreateOpen(false)}
        onCreated={(c) => {
          setSelected(c);
          void load();
        }}
      />
    </div>
  );
};
