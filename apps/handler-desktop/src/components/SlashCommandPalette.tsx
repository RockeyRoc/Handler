import React, { useEffect, useRef } from "react";
import {
  Cpu,
  FileText,
  ListChecks,
  MessageSquare,
  Minimize2,
  Plug,
  Sparkles,
  Target,
  Users,
} from "lucide-react";
import type { ProjectMode, SkillIndexEntry } from "../types/handler";

export type CoreSlashCommandId =
  | "goal"
  | "compact"
  | "small-model"
  | "plan"
  | "btw"
  | "teamwork"
  | "mcp"
  | "report";

export interface SlashPaletteItem {
  id: string;
  group: "core" | "skill";
  command: string;
  argHint?: string;
  description: string;
  needsArg?: boolean;
  iconKey: CoreSlashCommandId | "skill";
  category?: string;
  keywords: string[];
}

export const CORE_SLASH_COMMANDS: SlashPaletteItem[] = [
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
    id: "small-model",
    group: "core",
    command: "/small-model",
    description: "一键在「大模型精简提示词（默认）」与「小模型引导提示词」之间切换",
    needsArg: false,
    iconKey: "small-model",
    keywords: ["small-model", "guided", "minimal", "prompt", "小模型", "引导", "精简"],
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
  pentest: "渗透模式",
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

export function filterSlashPaletteItems(
  rawQuery: string,
  skills: SkillIndexEntry[],
  projectMode?: ProjectMode,
): { core: SlashPaletteItem[]; skills: SlashPaletteItem[]; flat: SlashPaletteItem[] } {
  const q = rawQuery.trim().replace(/^\/+/, "").toLowerCase();

  const coreScored = CORE_SLASH_COMMANDS.map((cmd, idx) => ({
    cmd,
    idx,
    score: fuzzyScore(q, [cmd.command.slice(1), cmd.command, cmd.description, ...cmd.keywords]),
  }))
    .filter((x) => !q || x.score > 0)
    .sort((a, b) => b.score - a.score || a.idx - b.idx)
    .map((x) => x.cmd);

  const skillCandidates = skills
    .filter((s) => (q ? true : isSkillMatchingProjectMode(s, projectMode)))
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
        : -20;
      return {
        skill: s,
        score: q ? baseScore + (modeBoost > 0 ? 5 : 0) : 10 + modeBoost,
        matched: !q || baseScore > 0,
      };
    })
    .filter((x) => x.matched)
    .sort((a, b) => b.score - a.score || a.skill.meta.name.localeCompare(b.skill.meta.name))
    .slice(0, q ? 12 : 8)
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
    skills: skillCandidates,
    flat: [...coreScored, ...skillCandidates],
  };
}

function renderPaletteIcon(iconKey: SlashPaletteItem["iconKey"]): React.ReactNode {
  const cls = "w-3.5 h-3.5 shrink-0 stroke-[1.75]";
  switch (iconKey) {
    case "goal":
      return <Target className={cls} />;
    case "compact":
      return <Minimize2 className={cls} />;
    case "small-model":
      return <Cpu className={cls} />;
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
  skillItems: SlashPaletteItem[];
  activeIndex: number;
  projectMode?: ProjectMode;
  promptProfile?: "minimal" | "guided";
  onHoverIndex: (idx: number) => void;
  onSelect: (item: SlashPaletteItem) => void;
}

export const SlashCommandPalette: React.FC<SlashCommandPaletteProps> = ({
  query,
  coreItems,
  skillItems,
  activeIndex,
  projectMode,
  promptProfile = "minimal",
  onHoverIndex,
  onSelect,
}) => {
  const activeRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    activeRef.current?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);

  const totalCount = coreItems.length + skillItems.length;
  if (totalCount === 0) return null;

  const renderRow = (item: SlashPaletteItem, flatIdx: number) => {
    const isActive = flatIdx === activeIndex;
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
        className={`w-full px-2.5 py-2 rounded-xl text-left flex items-center gap-2.5 transition-colors duration-100 ${
          isActive
            ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
            : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
        }`}
      >
        <span
          className={`w-6 h-6 rounded-lg flex items-center justify-center border shrink-0 transition-colors ${
            isActive
              ? "bg-[var(--bg-canvas)] border-[var(--border-strong)] text-[var(--text-primary)]"
              : "bg-[var(--bg-canvas)]/70 border-[var(--border-subtle)] text-[var(--text-secondary)]"
          }`}
        >
          {renderPaletteIcon(item.iconKey)}
        </span>

        <span className="min-w-0 flex-1 flex items-center justify-between gap-3">
          <span className="flex items-center gap-1.5 shrink-0">
            <span className="font-mono text-xs font-medium text-[var(--text-primary)]">
              {item.command}
            </span>
            {item.argHint && (
              <span className="font-mono text-[11px] text-[var(--text-muted)]">
                {item.argHint}
              </span>
            )}
            {item.id === "small-model" && (
              <span className="px-1.5 py-0.2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[9.5px] text-[var(--text-muted)]">
                当前: {promptProfile === "guided" ? "引导" : "精简"}
              </span>
            )}
          </span>
          <span className="text-[11px] text-[var(--text-muted)] truncate min-w-0 text-right">
            {item.description}
          </span>
        </span>
      </button>
    );
  };

  return (
    <div
      role="listbox"
      aria-label="斜杠命令面板"
      className="mb-2 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden z-40 animate-popover-in"
    >
      <div className="max-h-[320px] overflow-y-auto p-1.5 space-y-2">
        {coreItems.length > 0 && (
          <div className="space-y-0.5">
            <div className="px-2.5 pt-1 pb-0.5 flex items-center justify-between text-[10px] font-medium text-[var(--text-muted)] tracking-wide">
              <span>核心指令</span>
              <span className="font-mono text-[9.5px]">↑↓ 选择 · Enter / Tab 确认</span>
            </div>
            {coreItems.map((item, i) => renderRow(item, i))}
          </div>
        )}

        {skillItems.length > 0 && (
          <div className="space-y-0.5">
            {coreItems.length > 0 && (
              <div className="mx-2 border-t border-[var(--border-subtle)]" />
            )}
            <div className="px-2.5 pt-1 pb-0.5 flex items-center justify-between text-[10px] font-medium text-[var(--text-muted)] tracking-wide">
              <span>技能包</span>
              {projectMode && (
                <span className="px-1.5 py-0.2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[9.5px] font-mono">
                  {MODE_LABELS[projectMode]}
                  {query.trim() ? " · 模糊检索" : " · 按模式筛选"}
                </span>
              )}
            </div>
            {skillItems.map((item, i) => renderRow(item, coreItems.length + i))}
          </div>
        )}
      </div>
    </div>
  );
};
