export const PALETTE = {
  deckBg: "#121316",
  deckSurface: "#181a1f",
  deckSurfaceHi: "#21242b",
  deckBorder: "rgba(242, 239, 233, 0.10)",
  deckBorderStrong: "rgba(242, 239, 233, 0.22)",
  deckText: "#f2efe9",
  deckMuted: "#8a909b",

  paperBg: "#e5dec9",
  paperDeep: "#d6ceb6",
  paperInk: "#141518",
  paperMuted: "#5c584d",
  paperBorder: "rgba(20, 21, 24, 0.16)",

  crimson: "#eb3223",
  crimsonDeep: "#c92014",
  crimsonGlow: "#ff4738",

  noirBg: "#16181e",
  noirDeep: "#0c0d10",

  ok: "#22c55e",
  gold: "#d9b978",
} as const;

export const FONTS = {
  display: '"Space Grotesk", "Bahnschrift", system-ui, sans-serif',
  serif: '"Instrument Serif", Georgia, "Times New Roman", serif',
  sans: '"Space Grotesk", "Segoe UI Variable Text", system-ui, sans-serif',
  mono: '"JetBrains Mono", "Cascadia Mono", ui-monospace, monospace',
} as const;
