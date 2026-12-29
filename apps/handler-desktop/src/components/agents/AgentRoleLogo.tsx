import React from "react";
import {
  Binary,
  Bot,
  Compass,
  Cpu,
  Crosshair,
  Crown,
  Eye,
  FileText,
  Globe,
  KeyRound,
  Radar,
  RotateCcw,
  Scale,
  ShieldCheck,
  Sparkles,
  Target,
} from "lucide-react";

export interface AgentLogoStyle {
  bg: string;
  ring: string;
  fg: string;
  Icon: React.FC<{ className?: string }>;
}

export const AGENT_LOGO_MAP: Record<string, AgentLogoStyle> = {
  mainagent: {
    bg: "bg-amber-500/15",
    ring: "border-amber-500/35",
    fg: "text-amber-300",
    Icon: Crown,
  },
  goals: {
    bg: "bg-rose-500/15",
    ring: "border-rose-500/35",
    fg: "text-rose-300",
    Icon: Target,
  },
  planner: {
    bg: "bg-sky-500/15",
    ring: "border-sky-500/35",
    fg: "text-sky-300",
    Icon: Compass,
  },
  worker: {
    bg: "bg-emerald-500/15",
    ring: "border-emerald-500/35",
    fg: "text-emerald-300",
    Icon: Cpu,
  },
  judge: {
    bg: "bg-indigo-500/15",
    ring: "border-indigo-500/35",
    fg: "text-indigo-300",
    Icon: Scale,
  },
  reviewer: {
    bg: "bg-cyan-500/15",
    ring: "border-cyan-500/35",
    fg: "text-cyan-300",
    Icon: Eye,
  },
  auto: {
    bg: "bg-violet-500/15",
    ring: "border-violet-500/35",
    fg: "text-violet-300",
    Icon: Sparkles,
  },
  pentest: {
    bg: "bg-orange-500/15",
    ring: "border-orange-500/35",
    fg: "text-orange-300",
    Icon: Crosshair,
  },
  recon: {
    bg: "bg-teal-500/15",
    ring: "border-teal-500/35",
    fg: "text-teal-300",
    Icon: Radar,
  },
  web_auditor: {
    bg: "bg-blue-500/15",
    ring: "border-blue-500/35",
    fg: "text-blue-300",
    Icon: Globe,
  },
  pwn_reverse: {
    bg: "bg-fuchsia-500/15",
    ring: "border-fuchsia-500/35",
    fg: "text-fuchsia-300",
    Icon: Binary,
  },
  reporter: {
    bg: "bg-lime-500/15",
    ring: "border-lime-500/35",
    fg: "text-lime-300",
    Icon: FileText,
  },
  crypto_decoder: {
    bg: "bg-yellow-500/15",
    ring: "border-yellow-500/35",
    fg: "text-yellow-300",
    Icon: KeyRound,
  },
  ai_security_auditor: {
    bg: "bg-purple-500/15",
    ring: "border-purple-500/35",
    fg: "text-purple-300",
    Icon: ShieldCheck,
  },
  retester: {
    bg: "bg-pink-500/15",
    ring: "border-pink-500/35",
    fg: "text-pink-300",
    Icon: RotateCcw,
  },
};

export const ICON_KEY_MAP: Record<string, AgentLogoStyle> = {
  crown: AGENT_LOGO_MAP.mainagent,
  target: AGENT_LOGO_MAP.goals,
  map: AGENT_LOGO_MAP.planner,
  cpu: AGENT_LOGO_MAP.worker,
  "shield-check": AGENT_LOGO_MAP.judge,
  eye: AGENT_LOGO_MAP.reviewer,
  sparkles: AGENT_LOGO_MAP.auto,
  crosshair: AGENT_LOGO_MAP.pentest,
  radar: AGENT_LOGO_MAP.recon,
  globe: AGENT_LOGO_MAP.web_auditor,
  binary: AGENT_LOGO_MAP.pwn_reverse,
  key: AGENT_LOGO_MAP.crypto_decoder,
  shield: AGENT_LOGO_MAP.ai_security_auditor,
  "file-text": AGENT_LOGO_MAP.reporter,
  "rotate-ccw": AGENT_LOGO_MAP.retester,
};

export function AgentRoleLogo({
  slug,
  icon,
  size = "md",
}: {
  slug: string;
  icon?: string;
  size?: "sm" | "md";
}) {
  const style: AgentLogoStyle = AGENT_LOGO_MAP[slug] ??
    (icon ? ICON_KEY_MAP[icon] : undefined) ?? {
      bg: "bg-emerald-500/15",
      ring: "border-emerald-500/35",
      fg: "text-emerald-300",
      Icon: Bot,
    };
  const Icon = style.Icon;
  const boxCls = size === "sm" ? "w-7 h-7 rounded-lg" : "w-8 h-8 rounded-xl";
  const icoCls = size === "sm" ? "w-3.5 h-3.5" : "w-4 h-4";
  return (
    <span
      className={`${boxCls} ${style.bg} border ${style.ring} ${style.fg} flex items-center justify-center shrink-0`}
    >
      <Icon className={icoCls} />
    </span>
  );
}
