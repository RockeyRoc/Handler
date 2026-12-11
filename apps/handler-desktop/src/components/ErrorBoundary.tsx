import React from "react";
import { AlertTriangle, RotateCcw } from "lucide-react";

interface ErrorBoundaryState {
  hasError: boolean;
  message: string;
}

interface ErrorBoundaryProps {
  children: React.ReactNode;
}

export class ErrorBoundary extends React.Component<
  ErrorBoundaryProps,
  ErrorBoundaryState
> {
  constructor(props: ErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false, message: "" };
  }

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return {
      hasError: true,
      message: error?.message || String(error),
    };
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="h-screen w-screen flex items-center justify-center bg-[#171717] text-zinc-100 p-6">
          <div className="max-w-md w-full rounded-2xl bg-[#262626] border border-white/10 p-6 space-y-4 shadow-2xl">
            <div className="flex items-center gap-2.5 text-amber-300 font-semibold text-sm">
              <AlertTriangle className="w-5 h-5 shrink-0" />
              <span>界面渲染捕获到异常</span>
            </div>
            <div className="p-3 rounded-xl bg-[#171717] border border-white/10 text-xs font-mono text-zinc-300 break-all">
              {this.state.message}
            </div>
            <div className="flex justify-end">
              <button
                type="button"
                onClick={() => {
                  this.setState({ hasError: false, message: "" });
                  window.location.reload();
                }}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-zinc-100 text-zinc-900 text-xs font-medium hover:opacity-90 transition"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                <span>重置视图并重新加载</span>
              </button>
            </div>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}
