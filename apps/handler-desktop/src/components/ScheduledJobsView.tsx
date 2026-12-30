import React, { useEffect, useState } from "react";
import {
  Clock,
  Play,
  Plus,
  RefreshCw,
  ShieldAlert,
  Trash2,
} from "lucide-react";
import { v080Rpc, type ScheduledJobDto } from "../api/v080Rpc";
import { CapsuleSelect } from "./CapsuleSelect";
import type { WorkspaceSummaryDto } from "../types/handler";

type ScheduledWorkspaceItem = WorkspaceSummaryDto & { name?: string; project_slug?: string };

interface ScheduledJobsViewProps {
  workspaces: ScheduledWorkspaceItem[];
  activeWorkspacePath: string;
  onStatusToast?: (msg: string) => void;
}

/**
 * M5 §6.5: Scheduled Jobs panel (accessible via `⊞ 更多 ▸ 定时任务`).
 * Persists cron/interval security checks in `<HANDLER_HOME>/handler.db` (`scheduled_jobs`).
 */
export const ScheduledJobsView: React.FC<ScheduledJobsViewProps> = ({
  workspaces,
  activeWorkspacePath,
  onStatusToast,
}) => {
  const [jobs, setJobs] = useState<ScheduledJobDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [creating, setCreating] = useState(false);

  const [name, setName] = useState("");
  const [projectId, setProjectId] = useState(
    workspaces.find((w) => w.path === activeWorkspacePath)?.project_slug ||
      workspaces[0]?.project_slug ||
      "default",
  );
  const [cronExpr, setCronExpr] = useState("0 9 * * *");
  const [prompt, setPrompt] = useState("");

  const loadJobs = async () => {
    setLoading(true);
    try {
      const res = await v080Rpc<{ jobs: ScheduledJobDto[] }>("scheduler/list");
      setJobs(res.jobs || []);
    } catch {
      setJobs([]);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadJobs();
  }, []);

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !prompt.trim()) return;
    const ws = workspaces.find((w) => (w.project_slug || w.name) === projectId);
    try {
      await v080Rpc("scheduler/create", {
        name: name.trim(),
        project_id: projectId,
        workspace_path: ws?.path || activeWorkspacePath || "",
        prompt: prompt.trim(),
        cron_expr: cronExpr.trim() || "0 9 * * *",
        permission_policy: "restricted_ask",
        enabled: true,
      });
      setName("");
      setPrompt("");
      setCreating(false);
      onStatusToast?.("已创建定时巡检任务（默认受限权限运行）");
      await loadJobs();
    } catch (err) {
      onStatusToast?.(`创建失败: ${String(err)}`);
    }
  };

  const handleToggle = async (job: ScheduledJobDto) => {
    await v080Rpc("scheduler/toggle", { id: job.id, enabled: !job.enabled });
    await loadJobs();
  };

  const handleRunNow = async (job: ScheduledJobDto) => {
    await v080Rpc("scheduler/run_now", { id: job.id });
    onStatusToast?.(`已触发定时任务「${job.name}」（受限审批模式）`);
    await loadJobs();
  };

  const handleDelete = async (job: ScheduledJobDto) => {
    await v080Rpc("scheduler/delete", { id: job.id });
    onStatusToast?.(`已删除定时任务「${job.name}」`);
    await loadJobs();
  };

  return (
    <div className="h-full overflow-y-auto px-8 py-7 bg-[var(--bg-canvas)] text-[var(--text-primary)] animate-view-enter">
      <div className="max-w-[920px] mx-auto space-y-6">
        <div className="flex items-center justify-between gap-4">
          <div>
            <h1 className="font-editorial-serif text-[28px] leading-tight">定时任务</h1>
            <p className="text-[12.5px] text-[var(--text-muted)] mt-1">
              基于 Cron / 间隔表达式自动触发巡检与回归复测；命中高危或红线操作自动挂起进入审批队列
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void loadJobs()}
              className="p-2 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
              title="刷新"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            </button>
            <button
              type="button"
              onClick={() => setCreating((v) => !v)}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12.5px] font-medium hover:opacity-90 transition"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>新建定时任务</span>
            </button>
          </div>
        </div>

        {creating && (
          <form
            onSubmit={handleCreate}
            className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-5 space-y-4"
          >
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
              <div>
                <label className="block text-[11.5px] text-[var(--text-muted)] mb-1">任务名称</label>
                <input
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="例如：每日核心资产存活与回归复测"
                  className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12.5px]"
                  required
                />
              </div>
              <div>
                <label className="block text-[11.5px] text-[var(--text-muted)] mb-1">关联项目</label>
                <CapsuleSelect
                  size="sm"
                  value={projectId}
                  onChange={setProjectId}
                  options={
                    workspaces.length > 0
                      ? workspaces.map((w) => ({
                          value: w.project_slug || w.name || w.path || "default",
                          label: w.name || w.project_slug || w.path || "default",
                        }))
                      : [{ value: "default", label: "default" }]
                  }
                  className="w-full"
                />
              </div>
              <div>
                <label className="block text-[11.5px] text-[var(--text-muted)] mb-1">Cron 表达式</label>
                <input
                  value={cronExpr}
                  onChange={(e) => setCronExpr(e.target.value)}
                  placeholder="0 9 * * * 或 */30 * * * *"
                  className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12.5px] font-mono"
                />
              </div>
            </div>
            <div>
              <label className="block text-[11.5px] text-[var(--text-muted)] mb-1">自动执行指令 (Prompt)</label>
              <textarea
                rows={3}
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                placeholder="检查 scope.md 授权资产的增量变化与已知高危发现回归状态，输出简洁摘要..."
                className="w-full px-3 py-2 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12.5px]"
                required
              />
            </div>
            <div className="flex items-center justify-between">
              <span className="inline-flex items-center gap-1.5 text-[11.5px] text-amber-400/90">
                <ShieldAlert className="w-3.5 h-3.5" />
                默认策略：受限权限（restricted_ask），敏感或写操作自动挂起等待人工审批
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() => setCreating(false)}
                  className="px-3 py-1.5 rounded-lg text-[12px] text-[var(--text-secondary)] hover:bg-[var(--bg-card-hover)]"
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="px-3.5 py-1.5 rounded-lg bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-medium"
                >
                  保存任务
                </button>
              </div>
            </div>
          </form>
        )}

        {jobs.length === 0 ? (
          <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-10 text-center">
            <Clock className="w-7 h-7 text-[var(--text-muted)] mx-auto mb-2.5 stroke-[1.5]" />
            <div className="text-[13.5px] font-medium">暂无定时任务</div>
            <p className="text-[12px] text-[var(--text-muted)] mt-1">
              可创建定时资产变化巡检、漏洞回归复测或周期性知识库同步任务。
            </p>
          </div>
        ) : (
          <div className="space-y-2.5">
            {jobs.map((job) => (
              <div
                key={job.id}
                className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)] px-4 py-3.5 flex items-center justify-between gap-4"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="text-[13.5px] font-medium text-[var(--text-primary)] truncate">
                      {job.name}
                    </span>
                    <span className="px-2 py-0.5 rounded-full text-[10.5px] font-mono bg-[var(--bg-pill-dock)] text-[var(--text-secondary)]">
                      {job.cron_expr || `${job.interval_secs}s`}
                    </span>
                    <span className="px-2 py-0.5 rounded-full text-[10.5px] bg-[var(--bg-pill-dock)] text-[var(--text-muted)]">
                      {job.project_id}
                    </span>
                    <span className="px-2 py-0.5 rounded-full text-[10.5px] bg-amber-500/10 text-amber-300">
                      {job.permission_policy}
                    </span>
                  </div>
                  <p className="text-[12px] text-[var(--text-secondary)] line-clamp-1">
                    {job.prompt}
                  </p>
                  <div className="text-[11px] text-[var(--text-muted)] flex items-center gap-3">
                    <span>状态：{job.last_status}</span>
                    <span>累计运行：{job.run_count} 次</span>
                    {job.next_run_at && <span>下次计划：{job.next_run_at.slice(0, 16).replace("T", " ")}</span>}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onClick={() => void handleToggle(job)}
                    className={`px-2.5 py-1 rounded-lg text-[11.5px] border transition ${
                      job.enabled
                        ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                        : "border-[var(--border-subtle)] bg-[var(--bg-canvas)] text-[var(--text-muted)]"
                    }`}
                  >
                    {job.enabled ? "已启用" : "已暂停"}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleRunNow(job)}
                    className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                    title="立即触发一次"
                  >
                    <Play className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleDelete(job)}
                    className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/10 transition"
                    title="删除"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
