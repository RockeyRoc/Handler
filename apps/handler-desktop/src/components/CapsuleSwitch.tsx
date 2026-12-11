import React from "react";
import { motion } from "motion/react";

interface CapsuleSwitchProps {
  checked: boolean;
  onChange: () => void;
  disabled?: boolean;
  title?: string;
  ariaLabel?: string;
}

/**
 * Monochrome spring-animated capsule switch:
 * OFF: muted gray track + dark circular thumb on left
 * ON: crisp white track + dark circular thumb smoothly springs to right
 */
export const CapsuleSwitch: React.FC<CapsuleSwitchProps> = React.memo(
  ({ checked, onChange, disabled = false, title, ariaLabel }) => (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel || title}
      title={title}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        if (!disabled) onChange();
      }}
      className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full p-0.5 transition-colors duration-200 focus:outline-none ${
        checked
          ? "bg-white"
          : "bg-zinc-600/85 hover:bg-zinc-500/90"
      } ${disabled ? "opacity-45 cursor-not-allowed" : "cursor-pointer"}`}
    >
      <motion.span
        initial={false}
        animate={{ x: checked ? 16 : 0 }}
        transition={{
          type: "spring",
          stiffness: 540,
          damping: 32,
          mass: 0.65,
        }}
        className="block h-4 w-4 rounded-full bg-[#141416] shadow-sm pointer-events-none"
      />
    </button>
  ),
);

CapsuleSwitch.displayName = "CapsuleSwitch";
