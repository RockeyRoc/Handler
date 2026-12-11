import React, { useMemo, useRef, useState } from "react";
import { Check, ChevronDown } from "lucide-react";
import { PortalPopover } from "./PortalPopover";

export interface CapsuleSelectOption {
  value: string;
  label: string;
  hint?: string;
  icon?: React.ReactNode;
}

interface CapsuleSelectProps {
  value: string;
  onChange: (value: string) => void;
  options: CapsuleSelectOption[];
  placeholder?: string;
  disabled?: boolean;
  className?: string;
  menuClassName?: string;
  size?: "xs" | "sm";
}

/**
 * Capsule-rounded (`rounded-full`) dropdown replacement for native `<select>`,
 * keeping Handler v0.4's monochrome pill aesthetic across modals & panels.
 */
export const CapsuleSelect: React.FC<CapsuleSelectProps> = ({
  value,
  onChange,
  options,
  placeholder = "请选择",
  disabled = false,
  className = "",
  menuClassName = "",
  size = "sm",
}) => {
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);

  const selected = useMemo(
    () => options.find((o) => o.value === value) ?? null,
    [options, value],
  );

  const padCls = size === "xs" ? "px-3 py-1 text-[11px]" : "px-3.5 py-1.5 text-xs";

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        onClick={() => !disabled && setOpen((v) => !v)}
        className={`inline-flex items-center justify-between gap-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] transition disabled:opacity-50 disabled:cursor-not-allowed ${padCls} ${className}`}
      >
        <span className="flex items-center gap-1.5 min-w-0 truncate">
          {selected?.icon && <span className="shrink-0">{selected.icon}</span>}
          <span className="truncate">
            {selected ? selected.label : placeholder}
          </span>
        </span>
        <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
      </button>

      <PortalPopover
        open={open}
        anchorRef={triggerRef}
        onClose={() => setOpen(false)}
        placement="auto"
        offset={6}
      >
        <div
          className={`min-w-[180px] max-w-[300px] max-h-[280px] overflow-y-auto rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5 ${menuClassName}`}
        >
          {options.length === 0 ? (
            <div className="px-3 py-2 text-[11px] text-[var(--text-muted)]">
              暂无可选项
            </div>
          ) : (
            options.map((opt) => {
              const active = opt.value === value;
              return (
                <button
                  key={opt.value}
                  type="button"
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                  className={`w-full flex items-center justify-between gap-2 px-3 py-1.5 rounded-full text-xs transition ${
                    active
                      ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                      : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span className="flex items-center gap-2 min-w-0 truncate">
                    {opt.icon && <span className="shrink-0">{opt.icon}</span>}
                    <span className="truncate">{opt.label}</span>
                  </span>
                  <span className="flex items-center gap-1.5 shrink-0">
                    {opt.hint && (
                      <span className="text-[10px] text-[var(--text-muted)] font-mono">
                        {opt.hint}
                      </span>
                    )}
                    {active && <Check className="w-3.5 h-3.5" />}
                  </span>
                </button>
              );
            })
          )}
        </div>
      </PortalPopover>
    </>
  );
};
