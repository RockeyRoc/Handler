import React from "react";
import {
  Brain,
  Cloud,
  Code2,
  Cpu,
  FileSearch,
  Flag,
  Globe,
  KeyRound,
  Network,
  Radar,
  SearchCode,
  Shield,
  Smartphone,
  Workflow,
} from "lucide-react";

export interface SemanticCategoryMeta {
  id: string;
  label: string;
  group: "domain" | "scenario";
  icon: React.ReactNode;
}

export const SKILL_CATEGORIES: SemanticCategoryMeta[] = [
  // Group 1: 安全技术领域 (9)
  {
    id: "web-api",
    label: "Web 与 API 安全",
    group: "domain",
    icon: <Globe className="w-4 h-4 shrink-0" />,
  },
  {
    id: "binary-re",
    label: "二进制与逆向",
    group: "domain",
    icon: <Cpu className="w-4 h-4 shrink-0" />,
  },
  {
    id: "code-audit",
    label: "代码审计与供应链",
    group: "domain",
    icon: <SearchCode className="w-4 h-4 shrink-0" />,
  },
  {
    id: "internal-ad",
    label: "内网与域渗透",
    group: "domain",
    icon: <Network className="w-4 h-4 shrink-0" />,
  },
  {
    id: "cloud-native",
    label: "云原生与容器",
    group: "domain",
    icon: <Cloud className="w-4 h-4 shrink-0" />,
  },
  {
    id: "mobile-iot",
    label: "移动与物联网",
    group: "domain",
    icon: <Smartphone className="w-4 h-4 shrink-0" />,
  },
  {
    id: "crypto-web3",
    label: "密码学与 Web3",
    group: "domain",
    icon: <KeyRound className="w-4 h-4 shrink-0" />,
  },
  {
    id: "ai-security",
    label: "AI 与大模型安全",
    group: "domain",
    icon: <Brain className="w-4 h-4 shrink-0" />,
  },
  {
    id: "forensics-ir",
    label: "取证与应急响应",
    group: "domain",
    icon: <FileSearch className="w-4 h-4 shrink-0" />,
  },
  // Group 2: 实战场景与通用 (5)
  {
    id: "ctf",
    label: "CTF 竞赛专项",
    group: "scenario",
    icon: <Flag className="w-4 h-4 shrink-0" />,
  },
  {
    id: "src-bounty",
    label: "SRC 与众测",
    group: "scenario",
    icon: <Radar className="w-4 h-4 shrink-0" />,
  },
  {
    id: "red-blue",
    label: "红蓝对抗",
    group: "scenario",
    icon: <Shield className="w-4 h-4 shrink-0" />,
  },
  {
    id: "general-dev",
    label: "开发与通用效率",
    group: "scenario",
    icon: <Code2 className="w-4 h-4 shrink-0" />,
  },
  {
    id: "meta-orchestration",
    label: "编排与元技能",
    group: "scenario",
    icon: <Workflow className="w-4 h-4 shrink-0" />,
  },
];

export const SKILL_CATEGORY_LABEL_MAP: Record<string, string> = Object.fromEntries(
  SKILL_CATEGORIES.map((c) => [c.id, c.label]),
);

export const SKILL_CATEGORY_ICON_MAP: Record<string, React.ReactNode> = Object.fromEntries(
  SKILL_CATEGORIES.map((c) => [c.id, c.icon]),
);

export const PTES_STAGE_OPTIONS = [
  { value: "all", label: "全部环节" },
  { value: "recon", label: "信息收集" },
  { value: "scanning", label: "漏洞探测" },
  { value: "exploitation", label: "漏洞利用" },
  { value: "privesc", label: "权限提升" },
  { value: "post-exploit", label: "内网横向" },
  { value: "verification", label: "差分验证" },
  { value: "reporting", label: "报告交付" },
];

export const SKILL_ENV_OPTIONS = [
  { value: "all", label: "全部环境" },
  { value: "windows", label: "Windows 原生" },
  { value: "wsl", label: "需 WSL (Linux)" },
  { value: "cross", label: "跨平台通用" },
];

export function sourceBadgeLabel(source: string): string {
  switch (source) {
    case "builtin":
      return "Handler 精选";
    case "skills_sh":
      return "skills.sh";
    case "local":
      return "本地自定义";
    default:
      return "社区";
  }
}
