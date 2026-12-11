import React from "react";

interface ShimmerTextProps {
  text: string;
  className?: string;
}

export const ShimmerText: React.FC<ShimmerTextProps> = ({ text, className = "" }) => {
  return <span className={`shimmer-text ${className}`}>{text}</span>;
};
