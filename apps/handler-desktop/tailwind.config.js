/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        rail: "var(--bg-rail)",
        canvas: "var(--bg-canvas)",
        card: "var(--bg-card)",
        popover: "var(--bg-popover)",
        accent: "var(--accent-primary)",
      },
      fontFamily: {
        sans: [
          "Inter",
          "-apple-system",
          "BlinkMacSystemFont",
          '"SF Pro Text"',
          '"PingFang SC"',
          '"HarmonyOS Sans SC"',
          '"Microsoft YaHei UI"',
          '"Segoe UI"',
          "system-ui",
          "sans-serif",
        ],
        serif: [
          '"Source Serif 4"',
          "Georgia",
          "Cambria",
          '"Noto Serif SC"',
          '"Source Han Serif SC"',
          '"Songti SC"',
          '"PingFang SC"',
          "serif",
        ],
        mono: [
          '"JetBrains Mono"',
          '"Cascadia Code"',
          '"Fira Code"',
          "ui-monospace",
          "SFMono-Regular",
          "Menlo",
          "Monaco",
          "Consolas",
          "monospace",
        ],
      },
    },
  },
  plugins: [],
};
