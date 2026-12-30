import React, { useEffect, useRef } from "react";
import {
  FileText,
  Layers,
  ListChecks,
  MessageSquare,
  Minimize2,
  Plug,
  Search,
  Sparkles,
  Target,
  Users,
} from "lucide-react";
import type { McpServerConfig, ProjectMode, SkillIndexEntry } from "../types/handler";

export type CoreSlashCommandId =
  | "find-skill"
  | "context"
  | "goal"
  | "compact"
  | "plan"
  | "btw"
  | "teamwork"
  | "mcp"
  | "report";

export interface SlashPaletteItem {
  id: string;
  group: "core" | "skill" | "mcp";
  command: string;
  argHint?: string;
  description: string;
  needsArg?: boolean;
  iconKey: CoreSlashCommandId | "skill" | "mcp";
  category?: string;
  mounted?: boolean;
  transport?: string;
  keywords: string[];
}

export const CORE_SLASH_COMMANDS: SlashPaletteItem[] = [
  {
    id: "find-skill",
    group: "core",
    command: "/find-skill",
    argHint: "<关键词>",
    description: "按需检索全部已安装真实技能，在对话流展示发现卡并一键挂载（无自动注入）",
    needsArg: true,
    iconKey: "find-skill",
    keywords: ["find-skill", "skill", "search", "技能", "查找", "发现"],
  },
  {
    id: "context",
    group: "core",
    command: "/context",
    description: "查看 6 层 Claude Prompt Runtime 各段 Token 占用与静态前缀 KV-Cache 稳定性",
    needsArg: false,
    iconKey: "context",
    keywords: ["context", "prompt", "cache", "token", "上下文", "缓存"],
  },
  {
    id: "goal",
    group: "core",
    command: "/goal",
    argHint: "<目标>",
    description: "开启并同步靶标栏 Goal 自主推进模式，持续探索直至目标达成或命中红线",
    needsArg: true,
    iconKey: "goal",
    keywords: ["goal", "target", "auto", "目标", "靶标", "自主"],
  },
  {
    id: "compact",
    group: "core",
    command: "/compact",
    description: "立即无损压缩当前对话上下文，释放窗口并保留核心证据链",
    needsArg: false,
    iconKey: "compact",
    keywords: ["compact", "compress", "context", "压缩", "上下文"],
  },
  {
    id: "plan",
    group: "core",
    command: "/plan",
    description: "先制定严密分步攻防计划，确认后再执行",
    needsArg: true,
    iconKey: "plan",
    keywords: ["plan", "strategy", "计划", "方案", "分步"],
  },
  {
    id: "btw",
    group: "core",
    command: "/btw",
    argHint: "<问题>",
    description: "快速旁路提问，不污染、不中断当前主任务上下文",
    needsArg: true,
    iconKey: "btw",
    keywords: ["btw", "aside", "ask", "旁路", "提问", "问答"],
  },
  {
    id: "teamwork",
    group: "core",
    command: "/teamwork",
    description: "唤起多智能体协同军团（Cluster / Swarm），按攻击面并行分工",
    needsArg: false,
    iconKey: "teamwork",
    keywords: ["teamwork", "swarm", "cluster", "multi-agent", "协同", "集群", "多智能体"],
  },
  {
    id: "mcp",
    group: "core",
    command: "/mcp",
    argHint: "<名称>",
    description: "按需渐进挂载/调用指定 MCP 服务（避免默认全量暴露 Schema 浪费 Token）",
    needsArg: true,
    iconKey: "mcp",
    keywords: ["mcp", "mount", "tool", "server", "挂载", "连接器"],
  },
  {
    id: "report",
    group: "core",
    command: "/report",
    description: "一键调用 SRC 漏洞报告或 CTF WP 生成器",
    needsArg: false,
    iconKey: "report",
    keywords: ["report", "src", "writeup", "wp", "报告", "漏洞报告"],
  },
];

const MODE_LABELS: Record<ProjectMode, string> = {
  src: "SRC 模式",
  pentest: "评估模式",
  ctf: "CTF 模式",
  audit: "审计模式",
};

function fuzzyScore(query: string, candidates: string[]): number {
  const q = query.trim().toLowerCase();
  if (!q) return 1;
  let best = 0;
  for (const raw of candidates) {
    const s = raw.toLowerCase();
    if (!s) continue;
    if (s === q) return 100;
    if (s.startsWith(q)) {
      best = Math.max(best, 85);
      continue;
    }
    const idx = s.indexOf(q);
    if (idx >= 0) {
      best = Math.max(best, Math.max(50, 75 - idx));
      continue;
    }
    // Subsequence match
    let qi = 0;
    for (let si = 0; si < s.length && qi < q.length; si += 1) {
      if (s[si] === q[qi]) qi += 1;
    }
    if (qi === q.length) {
      best = Math.max(best, 30);
    }
  }
  return best;
}

function isSkillMatchingProjectMode(
  skill: SkillIndexEntry,
  projectMode?: ProjectMode,
): boolean {
  if (!projectMode) return true;
  const name = skill.meta.name.toLowerCase();
  const cat = (skill.meta.category || "").toLowerCase();
  const triggers = (skill.meta.triggers || []).join(" ").toLowerCase();
  const blob = `${name} ${cat} ${triggers}`;

  if (projectMode === "src") {
    if (name.startsWith("ctf-") || cat === "pwn" || cat === "pwn-re" || cat === "re" || name.includes("rop-") || name.includes("heap-") || name.includes("elf-")) {
      return false;
    }
    return true;
  }
  if (projectMode === "ctf") {
    if (name.startsWith("src-") && !name.includes("authz") && !name.includes("api")) {
      return false;
    }
    return true;
  }
  if (projectMode === "audit") {
    if (name.startsWith("ctf-") || name.includes("nmap-service") || name.includes("kerberoast") || name.includes("smb-relay")) {
      return false;
    }
    return (
      blob.includes("audit") ||
      blob.includes("code") ||
      blob.includes("review") ||
      blob.includes("rust") ||
      blob.includes("go-") ||
      blob.includes("python") ||
      blob.includes("js-") ||
      blob.includes("web") ||
      blob.includes("crypto") ||
      blob.includes("secret") ||
      blob.includes("report") ||
      blob.includes("jev") ||
      cat === "web" ||
      cat === "audit" ||
      cat === "crypto"
    );
  }
  // pentest: allow all except pure ctf writeup
  if (name === "ctf-writeup-composer") return false;
  return true;
}

function skillModeBoost(skill: SkillIndexEntry, projectMode?: ProjectMode): number {
  if (!projectMode) return 0;
  const name = skill.meta.name.toLowerCase();
  const cat = (skill.meta.category || "").toLowerCase();
  if (projectMode === "src" && (name.startsWith("src-") || cat === "web" || cat === "recon")) {
    return 15;
  }
  if (projectMode === "ctf" && (name.startsWith("ctf-") || cat === "pwn-re" || cat === "crypto" || cat === "web")) {
    return 15;
  }
  if (projectMode === "audit" && (name.includes("audit") || name.includes("review") || cat === "audit")) {
    return 15;
  }
  return 0;
}

const BUILTIN_MCP_FALLBACKS: { name: string; transport: string; desc: string }[] = [
  { name: "cve", transport: "builtin", desc: "内置 CVE 漏洞情报与最新 PoC 检索 MCP" },
  { name: "kb", transport: "builtin", desc: "内置离线安全知识库与方法论检索 MCP" },
  { name: "docker", transport: "builtin", desc: "内置隔离容器沙箱工具链 MCP" },
  { name: "kali-mcp", transport: "builtin", desc: "内置 Kali Linux 攻防工具桥接 MCP" },
];

export function filterSlashPaletteItems(
  rawQuery: string,
  skills: SkillIndexEntry[],
  projectMode?: ProjectMode,
  mcpServers: McpServerConfig[] = [],
  mountedMcpServers: string[] = [],
): {
  core: SlashPaletteItem[];
  mcp: SlashPaletteItem[];
  skills: SlashPaletteItem[];
  flat: SlashPaletteItem[];
} {
  const cleaned = rawQuery.replace(/^\/+/, "");
  const trimmed = cleaned.trim().toLowerCase();
  const isMcpPickerMode =
    trimmed === "mcp" ||
    cleaned.toLowerCase().startsWith("mcp ") ||
    trimmed.startsWith("mcp:");
  const mcpSubQuery = isMcpPickerMode
    ? cleaned.replace(/^mcp[\s:]*/i, "").trim().toLowerCase()
    : trimmed;

  const mountedSet = new Set(mountedMcpServers.map((s) => s.toLowerCase()));
  const mergedMcps: { name: string; transport: string; desc: string; offlineSafe: boolean }[] = [];
  const seenMcp = new Set<string>();
  for (const s of mcpServers) {
    const key = s.name.trim().toLowerCase();
    if (!key || seenMcp.has(key)) continue;
    seenMcp.add(key);
    mergedMcps.push({
      name: s.name.trim(),
      transport: s.transport || "stdio",
      desc: s.url
        ? `${s.transport.toUpperCase()} · ${s.url}`
        : s.command
          ? `${s.transport.toUpperCase()} · ${s.command}`
          : `${s.transport.toUpperCase()} MCP 服务`,
      offlineSafe: Boolean(s.offline_safe),
    });
  }
  for (const b of BUILTIN_MCP_FALLBACKS) {
    if (!seenMcp.has(b.name.toLowerCase())) {
      seenMcp.add(b.name.toLowerCase());
      mergedMcps.push({
        name: b.name,
        transport: b.transport,
        desc: b.desc,
        offlineSafe: true,
      });
    }
  }

  const mcpCandidates: SlashPaletteItem[] = isMcpPickerMode
    ? mergedMcps
        .map((srv) => {
          const score = mcpSubQuery
            ? fuzzyScore(mcpSubQuery, [srv.name, srv.transport, srv.desc])
            : 50 + (mountedSet.has(srv.name.toLowerCase()) ? 20 : 0);
          return { srv, score };
        })
        .filter((x) => !mcpSubQuery || x.score > 0)
        .sort(
          (a, b) =>
            b.score - a.score || a.srv.name.localeCompare(b.srv.name),
        )
        .map<SlashPaletteItem>(({ srv }) => ({
          id: `mcp:${srv.name}`,
          group: "mcp",
          command: `/mcp ${srv.name}`,
          description: srv.desc,
          needsArg: false,
          iconKey: "mcp",
          mounted: mountedSet.has(srv.name.toLowerCase()),
          transport: srv.transport,
          keywords: [srv.name, srv.transport, "mcp", srv.offlineSafe ? "offline" : "online"],
        }))
    : [];

  if (isMcpPickerMode) {
    return {
      core: [],
      mcp: mcpCandidates,
      skills: [],
      flat: mcpCandidates,
    };
  }

  const q = trimmed;

  const coreScored = CORE_SLASH_COMMANDS.map((cmd, idx) => ({
    cmd,
    idx,
    score: fuzzyScore(q, [cmd.command.slice(1), cmd.command, cmd.description, ...cmd.keywords]),
  }))
    .filter((x) => !q || x.score > 0)
    .sort((a, b) => b.score - a.score || a.idx - b.idx)
    .map((x) => x.cmd);

  // Show ALL configured real skills (no hard .slice(0, 24) truncation and no hiding skills by mode)
  // Mode-matched skills are boosted to the top while all 100+ skills remain accessible & searchable.
  const skillCandidates = skills
    .map((s) => {
      const baseScore = fuzzyScore(q, [
        s.meta.name,
        `/${s.meta.name}`,
        s.meta.summary || "",
        s.meta.category || "",
        ...(s.meta.triggers || []),
      ]);
      const modeBoost = isSkillMatchingProjectMode(s, projectMode)
        ? skillModeBoost(s, projectMode)
        : 0;
      return {
        skill: s,
        score: q ? baseScore + (modeBoost > 0 ? 5 : 0) : 10 + modeBoost,
        matched: !q || baseScore > 0,
      };
    })
    .filter((x) => x.matched)
    .sort((a, b) => b.score - a.score || a.skill.meta.name.localeCompare(b.skill.meta.name))
    .map<SlashPaletteItem>((x) => ({
      id: `skill:${x.skill.meta.name}`,
      group: "skill",
      command: `/${x.skill.meta.name}`,
      description: x.skill.meta.summary || `${x.skill.meta.category || "安全"}技能包`,
      needsArg: false,
      iconKey: "skill",
      category: x.skill.meta.category,
      keywords: x.skill.meta.triggers || [],
    }));

  return {
    core: coreScored,
    mcp: [],
    skills: skillCandidates,
    flat: [...coreScored, ...skillCandidates],
  };
}

function renderPaletteIcon(iconKey: SlashPaletteItem["iconKey"]): React.ReactNode {
  const cls = "w-3.5 h-3.5 shrink-0 stroke-[1.75]";
  switch (iconKey) {
    case "find-skill":
      return <Search className={cls} />;
    case "context":
      return <Layers className={cls} />;
    case "goal":
      return <Target className={cls} />;
    case "compact":
      return <Minimize2 className={cls} />;
    case "plan":
      return <ListChecks className={cls} />;
    case "btw":
      return <MessageSquare className={cls} />;
    case "teamwork":
      return <Users className={cls} />;
    case "mcp":
      return <Plug className={cls} />;
    case "report":
      return <FileText className={cls} />;
    default:
      return <Sparkles className={cls} />;
  }
}

interface SlashCommandPaletteProps {
  query: string;
  coreItems: SlashPaletteItem[];
  mcpItems?: SlashPaletteItem[];
  skillItems: SlashPaletteItem[];
  activeIndex: number;
  projectMode?: ProjectMode;
  onHoverIndex: (idx: number) => void;
  onSelect: (item: SlashPaletteItem) => void;
}

export const SlashCommandPalette: React.FC<SlashCommandPaletteProps> = ({
  query,
  coreItems,
  mcpItems = [],
  skillItems,
  activeIndex,
  projectMode,
  onHoverIndex,
  onSelect,
}) => {
  const activeRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    activeRef.current?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);

  const totalCount = coreItems.length + mcpItems.length + skillItems.length;
  if (totalCount === 0) return null;

  const renderRow = (item: SlashPaletteItem, flatIdx: number) => {
    const isActive = flatIdx === activeIndex;
    const displayLabel =
      item.group === "mcp"
        ? item.command.replace(/^\/mcp\s+/i, "")
        : item.command.replace(/^\//, "");
    return (
      <button
        key={item.id}
        ref={isActive ? activeRef : undefined}
        type="button"
        onMouseEnter={() => onHoverIndex(flatIdx)}
        onMouseDown={(e) => {
          e.preventDefault();
          onSelect(item);
        }}
        className={`w-full px-2.5 py-1.5 rounded-lg text-left flex items-center gap-2.5 transition-colors duration-75 ${
          isActive
            ? "bg-[#3b82f6] text-white"
            : "text-[var(--text-primary)]/90 hover:bg-white/[0.06]"
        }`}
      >
        <span
          className={`w-4 h-4 flex items-center justify-center shrink-0 ${
            isActive ? "text-white" : "text-[var(--text-muted)]"
          }`}
        >
          {renderPaletteIcon(item.iconKey)}
        </span>

        <span className="min-w-0 flex-1 flex items-center justify-between gap-2">
          <span className="flex items-center gap-1.5 truncate">
            <span className={`font-mono text-[12.5px] truncate ${isActive ? "text-white font-medium" : "text-[var(--text-primary)]"}`}>
              {displayLabel}
            </span>
            {item.argHint && (
              <span className={`font-mono text-[11px] ${isActive ? "text-white/80" : "text-[var(--text-muted)]"}`}>
                {item.argHint}
              </span>
            )}
          </span>
          {item.group === "mcp" && (
            <span
              className={`px-1.5 py-0.5 rounded-full text-[9.5px] font-mono shrink-0 ${
                item.mounted
                  ? isActive
                    ? "bg-white/20 text-white"
                    : "bg-emerald-500/20 text-emerald-300"
                  : isActive
                    ? "bg-white/15 text-white/90"
                    : "bg-white/[0.06] text-[var(--text-muted)]"
              }`}
            >
              {item.mounted ? "已挂载" : item.transport || "mcp"}
            </span>
          )}
        </span>
      </button>
    );
  };

  const allFlat = [...coreItems, ...mcpItems, ...skillItems];
  const activeItem = allFlat[Math.min(Math.max(activeIndex, 0), allFlat.length - 1)] ?? null;

  return (
    <div
      role="listbox"
      aria-label="斜杠命令面板"
      className="pointer-events-none absolute bottom-full left-0 right-0 mb-2 flex items-end gap-2 z-50 animate-popover-in"
    >
      {/* Left floating list matching Claude Code slash selector */}
      <div className="pointer-events-auto w-full sm:w-[292px] rounded-xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden">
        <div className="max-h-[252px] overflow-y-auto p-1.5 space-y-1.5">
          {coreItems.length > 0 && (
            <div className="space-y-0.5">
              <div className="px-2 pt-0.5 pb-0.5 flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                <span>核心指令</span>
                <span className="font-mono text-[9.5px]">/ Type to filter</span>
              </div>
              {coreItems.map((item, i) => renderRow(item, i))}
            </div>
          )}

          {mcpItems.length > 0 && (
            <div className="space-y-0.5">
              {coreItems.length > 0 && (
                <div className="mx-1.5 border-t border-[var(--border-subtle)]" />
              )}
              <div className="px-2 pt-0.5 pb-0.5 flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                <span>MCP 服务 ({mcpItems.length})</span>
                <span className="font-mono text-[9.5px]">回车按需挂载</span>
              </div>
              {mcpItems.map((item, i) => renderRow(item, coreItems.length + i))}
            </div>
          )}

          {skillItems.length > 0 && (
            <div className="space-y-0.5">
              {(coreItems.length > 0 || mcpItems.length > 0) && (
                <div className="mx-1.5 border-t border-[var(--border-subtle)]" />
              )}
              <div className="px-2 pt-0.5 pb-0.5 flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                <span>技能包 ({skillItems.length})</span>
                {projectMode && (
                  <span className="text-[9.5px] font-mono text-[var(--text-muted)]">
                    {MODE_LABELS[projectMode]}
                    {query.trim() ? " · 过滤" : ""}
                  </span>
                )}
              </div>
              {skillItems.map((item, i) =>
                renderRow(item, coreItems.length + mcpItems.length + i),
              )}
            </div>
          )}
        </div>
      </div>

      {/* Right detached floating detail tooltip card (1:1 reference video frame_010) */}
      {activeItem && (
        <div className="pointer-events-auto hidden sm:flex flex-col justify-between w-[276px] rounded-xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-3.5 text-xs">
          <div className="space-y-2">
            <div className="font-mono text-[12px] font-medium text-[var(--text-primary)] truncate">
              {activeItem.command}
              {activeItem.argHint ? ` ${activeItem.argHint}` : ""}
            </div>
            <p className="text-[12px] leading-relaxed text-[var(--text-secondary)]">
              {activeItem.description}
            </p>
            {activeItem.keywords.length > 0 && (
              <div className="flex flex-wrap gap-1 pt-0.5">
                {activeItem.keywords.slice(0, 5).map((kw) => (
                  <span
                    key={kw}
                    className="px-1.5 py-0.5 rounded bg-white/[0.05] font-mono text-[10px] text-[var(--text-muted)]"
                  >
                    {kw}
                  </span>
                ))}
              </div>
            )}
          </div>
          <div className="pt-2.5 mt-2.5 border-t border-[var(--border-subtle)] flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)]">
            <span>↑↓ 浏览 · Enter 精确插入</span>
            <span>URL / 路径不触发</span>
          </div>
        </div>
      )}
    </div>
  );
};
