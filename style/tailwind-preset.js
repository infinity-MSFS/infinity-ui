/**
 * infinity-ui — Tailwind preset (v3).
 *
 * Usage in your app's tailwind.config.js:
 *
 *   module.exports = {
 *     presets: [require("./vendor/infinity-ui/style/tailwind-preset.js")],
 *     content: [
 *       "./index.html",
 *       "./src/**\/*.rs",
 *       // Required: the library's own classes live in its Rust source, so
 *       // Tailwind must scan it or every component ships unstyled.
 *       "./vendor/infinity-ui/crates/infinity-ui/src/**\/*.rs",
 *     ],
 *   };
 *
 * The `accent` ramp resolves through the `--ac-*` custom properties defined in
 * `infinity-ui.css`, which is what makes retheming a CSS-variable change rather
 * than a rebuild.
 */
module.exports = {
  theme: {
    extend: {
      colors: {
        accent: {
          200: "rgb(var(--ac-200) / <alpha-value>)",
          300: "rgb(var(--ac-300) / <alpha-value>)",
          400: "rgb(var(--ac-400) / <alpha-value>)",
          500: "rgb(var(--ac-500) / <alpha-value>)",
          600: "rgb(var(--ac-600) / <alpha-value>)",
          700: "rgb(var(--ac-700) / <alpha-value>)",
          900: "rgb(var(--ac-900) / <alpha-value>)",
        },
      },

      // Drift loops for <BackgroundGradientAnimation/>.
      animation: {
        first: "iuiMoveVertical 30s linear infinite",
        second: "iuiMoveInCircle 20s reverse linear infinite",
        third: "iuiMoveInCircle 40s linear infinite",
        fourth: "iuiMoveHorizontal 40s linear infinite",
        fifth: "iuiMoveInCircle 20s linear infinite",
      },
      keyframes: {
        iuiMoveHorizontal: {
          "0%": { transform: "translateX(-50%) translateY(-10%)" },
          "50%": { transform: "translateX(50%) translateY(10%)" },
          "100%": { transform: "translateX(-50%) translateY(-10%)" },
        },
        iuiMoveInCircle: {
          "0%": { transform: "rotate(0deg)" },
          "50%": { transform: "rotate(180deg)" },
          "100%": { transform: "rotate(360deg)" },
        },
        iuiMoveVertical: {
          "0%": { transform: "translateY(-50%)" },
          "50%": { transform: "translateY(50%)" },
          "100%": { transform: "translateY(-50%)" },
        },
      },

      opacity: {
        14: "0.14",
        42: "0.42",
        56: "0.56",
        62: "0.62",
        68: "0.68",
        72: "0.72",
        78: "0.78",
      },
      boxShadow: {
        "glow-2xl": "0 2px 75px -15px var(--tw-shadow-color)",
      },
      fontFamily: {
        // Override in your own config if you ship a brand face
        sans: [
          "Inter",
          "system-ui",
          "-apple-system",
          "Segoe UI",
          "Helvetica",
          "Arial",
          "sans-serif",
        ],
        mono: [
          "ui-monospace",
          "SFMono-Regular",
          "Menlo",
          "Consolas",
          "monospace",
        ],
      },
    },
  },
};
