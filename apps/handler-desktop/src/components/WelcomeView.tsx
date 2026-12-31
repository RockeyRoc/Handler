import React, { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { BookOpen, Compass, GitBranch } from "lucide-react";
import { HandlerLogo } from "./BrandIcons";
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

  if (subView === "home") {
    return (
      <div className="flex-1 min-h-0 flex flex-col justify-between overflow-y-auto px-6 py-8 bg-[var(--bg-canvas)]">
        <motion.div
          key="welcome-home"
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.22, ease: [0.22, 1, 0.36, 1] }}
          className="w-full max-w-[700px] mx-auto my-auto flex flex-col items-center"
        >
          {/* Editorial Serif Greeting + Transparent Vector Handler Emblem (Claude Fig 5 aesthetic) */}
          <div className="flex items-center justify-center gap-3 mb-7 select-none">
            <HandlerLogo variant="mark" size={40} className="transition-transform duration-300 hover:scale-105" />
            <h1 className="font-editorial-serif text-[34px] sm:text-[39px] leading-tight text-[var(--text-primary)]">
              {greeting}
            </h1>
          </div>

          {/* Centered Clean Composer directly beneath greeting */}
          <div className="w-full">{composerElement}</div>

          {/* Subtle quiet quick-access bar preserving all 3 Handler starter views without Bento clutter */}
          <div className="mt-5 flex flex-wrap items-center justify-center gap-x-5 gap-y-2 text-[12px] text-[var(--text-muted)]">
            <button
              type="button"
              onClick={() => setSubView("scenarios")}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)] transition-colors"
            >
              <Compass className="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span>实战场景</span>
            </button>
            <button
              type="button"
              onClick={() => setSubView("guides")}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)] transition-colors"
            >
              <BookOpen className="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span>使用指南</span>
            </button>
            <button
              type="button"
              onClick={() => setSubView("handoff")}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)] transition-colors"
            >
              <GitBranch className="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span>会话接力</span>
            </button>
          </div>
        </motion.div>

        <div className="text-center text-[11.5px] text-[var(--text-muted)] opacity-60 pt-4 select-none">
          Handler v0.9.16 — 自主攻防编排与零幻觉安全工作台
        </div>
      </div>
    );
  }

  return (
    <div className="flex-1 min-h-0 flex flex-col justify-between overflow-y-auto px-6 pt-8 pb-5 bg-[var(--bg-canvas)]">
      <div className="w-full my-auto pb-6">
        <AnimatePresence mode="wait" initial={false}>
          {subView === "scenarios" && (
            <motion.div
              key="welcome-scenarios"
              initial={{ opacity: 0, x: 14 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: -10 }}
              transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            >
              <PracticeGalleryView
                onBack={() => setSubView("home")}
                onUseScenario={handleUseScenario}
              />
            </motion.div>
          )}

          {subView === "guides" && (
            <motion.div
              key="welcome-guides"
              initial={{ opacity: 0, x: 14 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: -10 }}
              transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            >
              <HandlerGuidesView onBack={() => setSubView("home")} />
            </motion.div>
          )}

          {subView === "handoff" && (
            <motion.div
              key="welcome-handoff"
              initial={{ opacity: 0, x: 14 }}
              animate={{ opacity: 1, x: 0 }}
              exit={{ opacity: 0, x: -10 }}
              transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            >
              <HandoffView
                onBack={() => setSubView("home")}
                onBindLocalFolderProject={onBindLocalFolderProject}
                onSshHostSaved={onSshHostSaved}
                onInjectGitHandoffPrompt={handleGitHandoff}
                onStatusToast={onStatusToast}
              />
            </motion.div>
          )}
        </AnimatePresence>
      </div>

      <div className="w-full max-w-[700px] mx-auto pt-2 shrink-0">{composerElement}</div>
    </div>
  );
};
