import React from "react";
import { BookOpen, Crosshair, History } from "lucide-react";

interface WelcomeViewProps {
  greeting: string;
  hasHistoryRun: boolean;
  onSelectSoloSwarmCard: () => void;
  onOpenArsenalCard: () => void;
  onResumeHistoryCard: () => void;
  composerElement: React.ReactNode;
}

export const WelcomeView: React.FC<WelcomeViewProps> = ({
  greeting,
  hasHistoryRun,
  onSelectSoloSwarmCard,
  onOpenArsenalCard,
  onResumeHistoryCard,
  composerElement,
}) => {
  return (
    <div className="flex-1 min-h-0 flex flex-col justify-between overflow-y-auto px-6 pt-12 pb-5">
      <div className="w-full max-w-3xl mx-auto space-y-7 my-auto pb-6">
        {/* Left-aligned Minimalist Greeting Header (v0.5) */}
        <div className="space-y-1.5 text-left">
          <h1 className="text-3xl sm:text-4xl font-semibold tracking-tight text-[var(--text-primary)]">
            {greeting}
          </h1>
          <p className="text-sm text-[var(--text-secondary)]">
            Handler — 自主攻防编排引擎与安全第二大脑
          </p>
        </div>

        {/* Asymmetric 3 Dark Bento Starter Cards */}
        <div className="grid grid-cols-1 md:grid-cols-12 gap-3">
          <button
            type="button"
            onClick={onSelectSoloSwarmCard}
            className="md:col-span-7 p-5 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition flex flex-col justify-between min-h-[156px]"
          >
            <div className="w-8 h-8 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center">
              <Crosshair className="w-4 h-4 text-[var(--text-secondary)]" />
            </div>
            <div className="space-y-1.5 pt-5">
              <div className="text-sm font-semibold text-[var(--text-primary)]">
                单兵与集群实战
              </div>
              <div className="text-xs text-[var(--text-secondary)] leading-relaxed">
                装填三门控差分探针或派发多 Agent 协同攻击链，所有发现经 HardGate + JEV 确定性定性入图。
              </div>
            </div>
          </button>

          <div className="md:col-span-5 flex flex-col gap-3">
            <button
              type="button"
              onClick={onOpenArsenalCard}
              className="flex-1 p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition space-y-2"
            >
              <BookOpen className="w-4 h-4 text-[var(--text-secondary)]" />
              <div className="text-xs font-semibold text-[var(--text-primary)]">
                武器库与 SkillOpt
              </div>
              <div className="text-[11px] text-[var(--text-secondary)] leading-snug">
                管理按需 Skill、7 大域工具链、MCP 总线与 brain.db
              </div>
            </button>

            <button
              type="button"
              onClick={onResumeHistoryCard}
              className="flex-1 p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition space-y-2"
            >
              <History className="w-4 h-4 text-[var(--text-secondary)]" />
              <div className="text-xs font-semibold text-[var(--text-primary)]">
                历史图谱接力
              </div>
              <div className="text-[11px] text-[var(--text-secondary)] leading-snug">
                {hasHistoryRun
                  ? "携带能力检查点与已确认节点继续推演"
                  : "打开当前项目概览与隔离工作区文件"}
              </div>
            </button>
          </div>
        </div>
      </div>

      {/* Bottom-anchored Clean Composer */}
      <div className="w-full max-w-3xl mx-auto pt-2 shrink-0">
        {composerElement}
      </div>
    </div>
  );
};
