/** @type {import('tailwindcss').Config} */
module.exports = {
  presets: [require("../../style/tailwind-preset.js")],
  content: [
    "./index.html",
    "./src/**/*.rs",
    "../../crates/infinity-ui/src/**/*.rs",
  ],
};
