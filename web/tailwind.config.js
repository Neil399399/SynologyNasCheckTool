const { heroui } = require("@heroui/theme");

/** @type {import('tailwindcss').Config} */
module.exports = {
  content: [
    './components/**/*.{js,ts,jsx,tsx,mdx}',
    './app/**/*.{js,ts,jsx,tsx,mdx}',
    './node_modules/@heroui/theme/dist/**/*.{js,ts,jsx,tsx}'
  ],
  theme: {
    extend: {
      fontFamily: {
        sans: ["var(--font-sans)"],
        mono: ["var(--font-mono)"],
      },
    },
  },
  darkMode: "class",
  plugins: [
    heroui({
      themes: {
        light: {
          colors: {
            // Indigo accent from the new design system (--accent #4f55e0).
            primary: {
              50: "#eef0fd",
              100: "#e0e3fb",
              200: "#c4c9f6",
              300: "#a3a9f0",
              400: "#7a80ea",
              500: "#4f55e0",
              600: "#3b40c4",
              700: "#3035a0",
              800: "#282c80",
              900: "#232662",
              DEFAULT: "#4f55e0",
              foreground: "#ffffff",
            },
            focus: "#4f55e0",
          },
        },
        dark: {
          colors: {
            primary: {
              50: "#232662",
              100: "#282c80",
              200: "#3035a0",
              300: "#3b40c4",
              400: "#4f55e0",
              500: "#6a6fe8",
              600: "#8a8eef",
              700: "#abaef4",
              800: "#cfd1f8",
              900: "#eef0fd",
              DEFAULT: "#6a6fe8",
              foreground: "#ffffff",
            },
            focus: "#6a6fe8",
          },
        },
      },
    }),
  ],
}
