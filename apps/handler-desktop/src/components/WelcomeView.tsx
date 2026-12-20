import React, { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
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
        <AnimatePresence mode="wait" initial={false}>
        {subView === "home" && (
          <motion.div
            key="welcome-home"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -6 }}
            transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            className="w-full max-w-3xl mx-auto space-y-6"
          >
            {/* Minimalist Greeting Header */}
            <div className="space-y-1.5 text-left">
              <h1 className="text-3xl sm:text-4xl font-semibold tracking-tight text-[var(--text-primary)]">
                {greeting}
              </h1>
              <p className="text-sm text-[var(--text-secondary)]">
                Handler v0.7.0 — 自主攻防编排引擎与零幻觉安全第二大脑
              </p>
            </div>

            {/* ClawsGO-style Asymmetric 2-Column Bento Starter Grid:
                Left tall card (实战 SCENARIOS) + Right stacked cards (指南 GUIDES / 接力 HANDOFF) */}
            <div className="grid grid-cols-1 sm:grid-cols-[1.22fr_1fr] sm:grid-rows-2 gap-3">
              {/* Left Lead Card: 实战 SCENARIOS (spans 2 rows) */}
              <button
                type="button"
                onClick={() => setSubView("scenarios")}
                className="group relative sm:row-span-2 min-h-[276px] sm:min-h-[304px] rounded-[22px] bg-[var(--bg-bento)] hover:bg-[var(--bg-bento-hover)] ring-1 ring-[var(--ring-card)] hover:ring-[var(--ring-card-focus)] hover:-translate-y-0.5 shadow-[0_6px_24px_rgba(0,0,0,0.08)] p-6 text-left transition-all duration-200 overflow-hidden flex flex-col justify-between"
              >
                <div className="relative z-10 space-y-2.5">
                  <div className="flex items-baseline gap-2.5">
                    <span className="text-[19px] font-semibold tracking-tight text-[var(--text-primary)]">
                      实战
                    </span>
                    <span className="text-[11px] font-mono font-medium uppercase tracking-[0.14em] text-[var(--text-muted)]">
                      SCENARIOS
                    </span>
                  </div>
                  <p className="text-[13px] leading-relaxed text-[var(--text-secondary)] max-w-[300px]">
                    从攻防演练到零幻觉取证，看 Handler 完整做完的 6 大实战场景
                  </p>
                </div>

                {/* Minimalist Flat Line-Art Illustration: Hacker Glider (matched to Guides & Handoff style) */}
                <div
                  aria-hidden="true"
                  className="relative z-10 mt-2 flex items-end justify-center pointer-events-none select-none"
                >
                  <svg
                    viewBox="0 0 260 168"
                    className="w-[238px] h-[154px] transition-transform duration-300 group-hover:scale-[1.03]"
                    fill="none"
                  >
                    {/* Subtle plus sparkles (identical stroke weight to Guides & Handoff) */}
                    <g stroke="#8ec2a5" strokeOpacity="0.65" strokeWidth="1.3" strokeLinecap="round">
                      <path d="M68 34v6M65 37h6" />
                      <path d="M214 48v6M211 51h6" />
                      <path d="M84 142v5M81.5 144.5h5" />
                    </g>

                    {/* Left floating reticle badge (01) */}
                    <g stroke="#8ec2a5" strokeWidth="1.3">
                      <circle cx="38" cy="84" r="19" fill="#8ec2a5" fillOpacity="0.07" />
                      <circle cx="38" cy="84" r="12.5" strokeOpacity="0.55" />
                      <circle cx="38" cy="84" r="4.5" fill="#8ec2a5" fillOpacity="0.18" />
                      <path d="M38 65v4.5M38 98.5v4.5M19 84h4.5M52.5 84h4.5" strokeOpacity="0.68" strokeLinecap="round" />
                      <path
                        d="M57 84h18"
                        strokeOpacity="0.38"
                        strokeWidth="1.15"
                        strokeDasharray="2.5 3.5"
                        strokeLinecap="round"
                      />
                    </g>
                    <text
                      x="38"
                      y="114"
                      textAnchor="middle"
                      fill="#8ec2a5"
                      fillOpacity="0.58"
                      fontSize="7.5"
                      fontFamily="monospace"
                    >
                      01
                    </text>

                    {/* Outer flat technical orbit rings (matching Guides compass ring language) */}
                    <g stroke="#8ec2a5" strokeLinecap="round">
                      <circle cx="144" cy="84" r="61" strokeOpacity="0.2" strokeWidth="1.1" />
                      <circle
                        cx="144"
                        cy="84"
                        r="53"
                        strokeOpacity="0.32"
                        strokeWidth="1.05"
                        strokeDasharray="2.5 4"
                      />
                      <path d="M144 16v7M144 145v7M76 84h7M205 84h7" strokeOpacity="0.45" strokeWidth="1.2" />
                    </g>

                    {/* Precision 3x3 Flat Matte Glider Grid */}
                    <g>
                      <rect
                        x="99"
                        y="39"
                        width="90"
                        height="90"
                        rx="10"
                        fill="#8ec2a5"
                        fillOpacity="0.06"
                        stroke="#8ec2a5"
                        strokeWidth="1.45"
                      />
                      {/* Inner 3x3 grid hairlines */}
                      <g stroke="#8ec2a5" strokeOpacity="0.48" strokeWidth="1.15">
                        <line x1="129" y1="39" x2="129" y2="129" />
                        <line x1="159" y1="39" x2="159" y2="129" />
                        <line x1="99" y1="69" x2="189" y2="69" />
                        <line x1="99" y1="99" x2="189" y2="99" />
                      </g>

                      {/* Diagonal dotted propagation trail (matching Guides & Handoff dash rhythm) */}
                      <line
                        x1="106"
                        y1="46"
                        x2="207"
                        y2="147"
                        stroke="#8ec2a5"
                        strokeOpacity="0.58"
                        strokeWidth="1.25"
                        strokeDasharray="2.5 3.5"
                        strokeLinecap="round"
                      />
                      <path
                        d="M200.5 147h7v-7"
                        stroke="#8ec2a5"
                        strokeOpacity="0.85"
                        strokeWidth="1.4"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                      />

                      {/* Next-step faint flat echo cell */}
                      <circle
                        cx="195"
                        cy="135"
                        r="3.2"
                        stroke="#8ec2a5"
                        strokeOpacity="0.45"
                        strokeWidth="1.15"
                      />

                      {/* The 5 Iconic Glider Cells — pure flat matte style matching Compass & Handoff */}
                      {[
                        { cx: 144, cy: 54 },
                        { cx: 174, cy: 84 },
                        { cx: 114, cy: 114 },
                        { cx: 144, cy: 114 },
                        { cx: 174, cy: 114 },
                      ].map((cell, idx) => (
                        <g key={idx}>
                          <circle
                            cx={cell.cx}
                            cy={cell.cy}
                            r="10.2"
                            fill="#8ec2a5"
                            fillOpacity="0.12"
                            stroke="#8ec2a5"
                            strokeOpacity="0.5"
                            strokeWidth="1"
                          />
                          <circle
                            cx={cell.cx}
                            cy={cell.cy}
                            r="7.4"
                            fill="#8ec2a5"
                            fillOpacity="0.82"
                          />
                        </g>
                      ))}
                    </g>
                  </svg>
                </div>
              </button>

              {/* Top-Right Card: 指南 GUIDES */}
              <button
                type="button"
                onClick={() => setSubView("guides")}
                className="group relative min-h-[144px] rounded-[22px] bg-[var(--bg-bento)] hover:bg-[var(--bg-bento-hover)] ring-1 ring-[var(--ring-card)] hover:ring-[var(--ring-card-focus)] hover:-translate-y-0.5 shadow-[0_6px_24px_rgba(0,0,0,0.08)] p-5 text-left transition-all duration-200 overflow-hidden flex flex-col justify-between"
              >
                <div className="relative z-10 space-y-2 max-w-[62%]">
                  <div className="flex items-baseline gap-2.5">
                    <span className="text-[18px] font-semibold tracking-tight text-[var(--text-primary)]">
                      指南
                    </span>
                    <span className="text-[11px] font-mono font-medium uppercase tracking-[0.14em] text-[var(--text-muted)]">
                      GUIDES
                    </span>
                  </div>
                  <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                    多 MCP 武器库、路由档位、JEV 取证闭环怎么用
                  </p>
                </div>

                {/* Minimalist Warm-Gold Compass Line-Art (bottom-right) */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none select-none absolute right-4 bottom-3 transition-transform duration-300 group-hover:scale-[1.04]"
                >
                  <svg viewBox="0 0 132 104" className="w-[122px] h-[96px]" fill="none">
                    {/* Dotted navigation trail */}
                    <path
                      d="M12 90c14-3 22-14 34-12 10 2 14-6 20-12"
                      stroke="#cbb88c"
                      strokeOpacity="0.45"
                      strokeWidth="1.2"
                      strokeDasharray="2.5 3.5"
                      strokeLinecap="round"
                    />
                    <circle cx="10" cy="91" r="2.2" stroke="#cbb88c" strokeOpacity="0.7" strokeWidth="1.2" />

                    {/* Sparkles */}
                    <g stroke="#d4c094" strokeOpacity="0.65" strokeWidth="1.3" strokeLinecap="round">
                      <path d="M118 22v6M115 25h6" />
                      <path d="M120 82v5M117.5 84.5h5" />
                    </g>

                    {/* Compass crown */}
                    <circle cx="84" cy="14" r="5" stroke="#cbb88c" strokeWidth="1.4" />
                    <rect x="79" y="19" width="10" height="5" rx="1.5" stroke="#cbb88c" strokeWidth="1.3" fill="#cbb88c" fillOpacity="0.14" />

                    {/* Compass body */}
                    <circle cx="84" cy="56" r="32" fill="#cbb88c" fillOpacity="0.08" stroke="#cbb88c" strokeWidth="1.5" />
                    <circle cx="84" cy="56" r="26" stroke="#cbb88c" strokeOpacity="0.65" strokeWidth="1.1" />
                    <circle cx="84" cy="56" r="20" stroke="#cbb88c" strokeOpacity="0.3" strokeWidth="1" strokeDasharray="2 3" />

                    {/* Cardinal ticks */}
                    <g stroke="#cbb88c" strokeOpacity="0.75" strokeWidth="1.2" strokeLinecap="round">
                      <path d="M84 31v4M84 77v4M59 56h4M105 56h4" />
                    </g>
                    <text x="84" y="42" textAnchor="middle" fill="#d8c69c" fontSize="7" fontFamily="monospace">
                      N
                    </text>

                    {/* Compass needle */}
                    <polygon
                      points="84,38 89,56 84,53 79,56"
                      fill="#d8c69c"
                      fillOpacity="0.82"
                    />
                    <polygon
                      points="84,74 89,56 84,59 79,56"
                      fill="#cbb88c"
                      fillOpacity="0.22"
                      stroke="#cbb88c"
                      strokeWidth="1"
                    />
                    <circle cx="84" cy="56" r="2.6" fill="#1e1e1e" stroke="#e2d1aa" strokeWidth="1.3" />
                  </svg>
                </div>
              </button>

              {/* Bottom-Right Card: 接力 HANDOFF */}
              <button
                type="button"
                onClick={() => setSubView("handoff")}
                className="group relative min-h-[144px] rounded-[22px] bg-[var(--bg-bento)] hover:bg-[var(--bg-bento-hover)] ring-1 ring-[var(--ring-card)] hover:ring-[var(--ring-card-focus)] hover:-translate-y-0.5 shadow-[0_6px_24px_rgba(0,0,0,0.08)] p-5 text-left transition-all duration-200 overflow-hidden flex flex-col justify-between"
              >
                <div className="relative z-10 space-y-2 max-w-[58%]">
                  <div className="flex items-baseline gap-2.5">
                    <span className="text-[18px] font-semibold tracking-tight text-[var(--text-primary)]">
                      接力
                    </span>
                    <span className="text-[11px] font-mono font-medium uppercase tracking-[0.14em] text-[var(--text-muted)]">
                      HANDOFF
                    </span>
                  </div>
                  <p className="text-[13px] leading-relaxed text-[var(--text-secondary)]">
                    在 Handler 里继续你已有的项目
                  </p>
                </div>

                {/* Minimalist Steel-Blue Handoff Folder -> Terminal Line-Art (bottom-right) */}
                <div
                  aria-hidden="true"
                  className="pointer-events-none select-none absolute right-4 bottom-2.5 transition-transform duration-300 group-hover:scale-[1.04]"
                >
                  <svg viewBox="0 0 154 96" className="w-[144px] h-[90px]" fill="none">
                    {/* Sparkle */}
                    <path
                      d="M28 24v5M25.5 26.5h5"
                      stroke="#91b4dc"
                      strokeOpacity="0.65"
                      strokeWidth="1.3"
                      strokeLinecap="round"
                    />

                    {/* Dashed handoff arc */}
                    <path
                      d="M42 48c8-18 22-24 38-20"
                      stroke="#91b4dc"
                      strokeOpacity="0.5"
                      strokeWidth="1.2"
                      strokeDasharray="2.5 3.5"
                      strokeLinecap="round"
                    />

                    {/* Left project archive tray */}
                    <g stroke="#91b4dc" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round">
                      <path d="M12 64l8-11h34l8 11" fill="#91b4dc" fillOpacity="0.08" />
                      <rect x="12" y="64" width="50" height="22" rx="3" fill="#91b4dc" fillOpacity="0.14" />
                      <path d="M27 72h20" strokeOpacity="0.7" />
                      {/* Stacked docs inside tray */}
                      <rect x="20" y="47" width="18" height="12" rx="1.5" fill="#1b222c" />
                      <rect x="34" y="50" width="18" height="11" rx="1.5" fill="#1b222c" />
                    </g>

                    {/* Right Handler workspace window */}
                    <g stroke="#91b4dc" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round">
                      <rect x="74" y="16" width="70" height="70" rx="6" fill="#91b4dc" fillOpacity="0.09" />
                      <path d="M74 27h70" strokeOpacity="0.6" />
                      <circle cx="81" cy="21.5" r="1.4" fill="#91b4dc" />
                      <circle cx="86.5" cy="21.5" r="1.4" fill="#91b4dc" fillOpacity="0.6" />
                      <circle cx="92" cy="21.5" r="1.4" fill="#91b4dc" fillOpacity="0.35" />
                      {/* Sidebar + editor split */}
                      <path d="M93 27v59" strokeOpacity="0.45" />
                      <path d="M79 36h9M79 42h7M79 48h9" strokeOpacity="0.55" />
                      {/* Terminal / code lines */}
                      <path d="M100 37h26M100 44h34M100 51h22M100 58h30" strokeOpacity="0.65" />
                      <rect x="100" y="66" width="36" height="13" rx="2.5" fill="#91b4dc" fillOpacity="0.14" strokeOpacity="0.7" />
                    </g>
                  </svg>
                </div>
              </button>
            </div>
          </motion.div>
        )}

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

      {/* Bottom-anchored Clean Composer */}
      <div className="w-full max-w-3xl mx-auto pt-2 shrink-0">
        {composerElement}
      </div>
    </div>
  );
};
