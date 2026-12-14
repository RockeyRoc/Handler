import React, { useState } from "react";
import { Compass, Crosshair, FolderGit2 } from "lucide-react";
import { PracticeGalleryView } from "./PracticeGalleryView";
import { HandlerGuidesView } from "./HandlerGuidesView";
import { HandoffView } from "./HandoffView";

type WelcomeSubView = "home" | "scenarios" | "guides" | "handoff";

interface WelcomeViewProps {
  greeting: string;
  hasHistoryRun: boolean;
  onInjectScenarioPrompt: (prompt: string, mode: "solo" | "master_worker" | "swarm") => void;
  onBindLocalFolderProject: (dirPath: string) => Promise<void>;
  onSshHostSaved: (hostId: string, alias: string) => Promise<void>;
  onInjectGitHandoffPrompt: (prompt: string) => void;
  onStatusToast: (msg: string) => void;
  composerElement: React.ReactNode;
}

export const WelcomeView: React.FC<WelcomeViewProps> = ({
  greeting,
  onInjectScenarioPrompt,
  onBindLocalFolderProject,
  onSshHostSaved,
  onInjectGitHandoffPrompt,
  onStatusToast,
  composerElement,
}) => {
  const [subView, setSubView] = useState<WelcomeSubView>("home");

  const handleUseScenario = (prompt: string, mode: "solo" | "master_worker" | "swarm") => {
    onInjectScenarioPrompt(prompt, mode);
    setSubView("home");
  };

  const handleGitHandoff = (prompt: string) => {
    onInjectGitHandoffPrompt(prompt);
    setSubView("home");
  };

  return (
    <div className="flex-1 min-h-0 flex flex-col justify-between overflow-y-auto px-6 pt-10 pb-5">
      <div className="w-full my-auto pb-6">
        {subView === "home" && (
          <div className="w-full max-w-3xl mx-auto space-y-7">
            {/* Minimalist Greeting Header */}
            <div className="space-y-1.5 text-left">
              <h1 className="text-3xl sm:text-4xl font-semibold tracking-tight text-[var(--text-primary)]">
                {greeting}
              </h1>
              <p className="text-sm text-[var(--text-secondary)]">
                Handler v0.6.6 — 自主攻防编排引擎与零幻觉安全第二大脑
              </p>
            </div>

            {/* 3-Pillar Starter Cards: 实战 / 指南 / 接力 */}
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
              <button
                type="button"
                onClick={() => setSubView("scenarios")}
                className="group p-5 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-emerald-500/45 text-left transition flex flex-col justify-between min-h-[164px]"
              >
                <div className="flex items-center justify-between">
                  <div className="w-9 h-9 rounded-xl bg-emerald-500/12 border border-emerald-500/30 flex items-center justify-center">
                    <Crosshair className="w-4 h-4 text-emerald-400" />
                  </div>
                  <span className="text-[10px] font-mono uppercase tracking-wider text-emerald-400/80">
                    SCENARIOS
                  </span>
                </div>
                <div className="space-y-1.5 pt-5">
                  <div className="text-[15px] font-semibold text-[var(--text-primary)] group-hover:text-white">
                    实战
                  </div>
                  <div className="text-xs text-[var(--text-secondary)] leading-relaxed">
                    6 大攻防实战场景画廊与可视化预览，一键注入高质量结构化提示词开跑。
                  </div>
                </div>
              </button>

              <button
                type="button"
                onClick={() => setSubView("guides")}
                className="group p-5 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-indigo-500/45 text-left transition flex flex-col justify-between min-h-[164px]"
              >
                <div className="flex items-center justify-between">
                  <div className="w-9 h-9 rounded-xl bg-indigo-500/12 border border-indigo-500/30 flex items-center justify-center">
                    <Compass className="w-4 h-4 text-indigo-400" />
                  </div>
                  <span className="text-[10px] font-mono uppercase tracking-wider text-indigo-400/80">
                    GUIDES
                  </span>
                </div>
                <div className="space-y-1.5 pt-5">
                  <div className="text-[15px] font-semibold text-[var(--text-primary)] group-hover:text-white">
                    指南
                  </div>
                  <div className="text-xs text-[var(--text-secondary)] leading-relaxed">
                    了解多 MCP 武器库、legion / judge / local 三档路由与 JEV 零幻觉取证闭环。
                  </div>
                </div>
              </button>

              <button
                type="button"
                onClick={() => setSubView("handoff")}
                className="group p-5 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-sky-500/45 text-left transition flex flex-col justify-between min-h-[164px]"
              >
                <div className="flex items-center justify-between">
                  <div className="w-9 h-9 rounded-xl bg-sky-500/12 border border-sky-500/30 flex items-center justify-center">
                    <FolderGit2 className="w-4 h-4 text-sky-400" />
                  </div>
                  <span className="text-[10px] font-mono uppercase tracking-wider text-sky-400/80">
                    HANDOFF
                  </span>
                </div>
                <div className="space-y-1.5 pt-5">
                  <div className="text-[15px] font-semibold text-[var(--text-primary)] group-hover:text-white">
                    接力
                  </div>
                  <div className="text-xs text-[var(--text-secondary)] leading-relaxed">
                    无缝续接本地项目文件夹、SSH 远程服务器或 Git 仓库安全审计。
                  </div>
                </div>
              </button>
            </div>
          </div>
        )}

        {subView === "scenarios" && (
          <PracticeGalleryView
            onBack={() => setSubView("home")}
            onUseScenario={handleUseScenario}
          />
        )}

        {subView === "guides" && (
          <HandlerGuidesView onBack={() => setSubView("home")} />
        )}

        {subView === "handoff" && (
          <HandoffView
            onBack={() => setSubView("home")}
            onBindLocalFolderProject={onBindLocalFolderProject}
            onSshHostSaved={onSshHostSaved}
            onInjectGitHandoffPrompt={handleGitHandoff}
            onStatusToast={onStatusToast}
          />
        )}
      </div>

      {/* Bottom-anchored Clean Composer */}
      <div className="w-full max-w-3xl mx-auto pt-2 shrink-0">
        {composerElement}
      </div>
    </div>
  );
};
