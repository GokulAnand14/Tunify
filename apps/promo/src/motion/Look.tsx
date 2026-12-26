import React from "react";
import { useCurrentFrame } from "remotion";
import { Grain, Vignette, alpha } from "./Polish";

export type TunifyLookName = "paper" | "noir" | "crimson";

export interface TunifyLook {
  name: TunifyLookName;
  dark: boolean;
  bg: [string, string, string];
  light: string;
  ink: string;
  ink2: string;
  accent: string;
  surface: string;
  border: string;
  shadow: string;
}

export const TUNIFY_LOOKS: Record<TunifyLookName, TunifyLook> = {
  paper: {
    name: "paper",
    dark: false,
    bg: ["#ece6d4", "#e5dec9", "#d8d0ba"],
    light: "#fffaf0",
    ink: "#141518",
    ink2: "#5c584d",
    accent: "#eb3223",
    surface: "#f5f1e4",
    border: "rgba(20, 21, 24, 0.14)",
    shadow: "#231d14",
  },
  noir: {
    name: "noir",
    dark: true,
    bg: ["#191b22", "#121316", "#0b0c0f"],
    light: "#eb3223",
    ink: "#f2efe9",
    ink2: "#8a909b",
    accent: "#eb3223",
    surface: "#181a1f",
    border: "rgba(242, 239, 233, 0.12)",
    shadow: "#000000",
  },
  crimson: {
    name: "crimson",
    dark: true,
    bg: ["#f23b2c", "#eb2d1e", "#c92014"],
    light: "#ff8578",
    ink: "#ffffff",
    ink2: "rgba(255, 255, 255, 0.82)",
    accent: "#141518",
    surface: "#141518",
    border: "rgba(255, 255, 255, 0.24)",
    shadow: "#240502",
  },
};

export const Stage: React.FC<{
  look: TunifyLook;
  keyLight?: { x: number; y: number };
  fill?: { x: number; y: number } | null;
  breathe?: number;
  grain?: number;
  vignette?: number;
  children?: React.ReactNode;
}> = ({
  look,
  keyLight = { x: 0.36, y: 0.22 },
  fill = { x: 0.82, y: 0.88 },
  breathe = 0.4,
  grain,
  vignette,
  children,
}) => {
  const frame = useCurrentFrame();
  const b = 1 + breathe * 0.12 * Math.sin(frame / 65);
  const [t, m, btm] = look.bg;
  const kAlpha = look.dark ? 0.26 * b : 0.72;
  const fAlpha = look.dark ? 0.14 : 0.08;

  return (
    <div
      style={{
        position: "absolute",
        inset: 0,
        overflow: "hidden",
        background: `linear-gradient(175deg, ${t} 0%, ${m} 54%, ${btm} 100%)`,
      }}
    >
      <div
        style={{
          position: "absolute",
          inset: 0,
          pointerEvents: "none",
          background:
            `radial-gradient(ellipse 68% 66% at ${keyLight.x * 100}% ${keyLight.y * 100}%, ${alpha(
              look.light,
              kAlpha
            )} 0%, ${alpha(look.light, 0)} 72%)` +
            (fill
              ? `, radial-gradient(ellipse 56% 58% at ${fill.x * 100}% ${fill.y * 100}%, ${alpha(
                  look.accent,
                  fAlpha
                )} 0%, ${alpha(look.accent, 0)} 70%)`
              : ""),
        }}
      />
      {children}
      <Vignette
        strength={vignette ?? (look.dark ? 0.38 : 0.14)}
        color={look.dark ? "#050608" : "#2e2920"}
        inner={0.48}
      />
      <Grain
        opacity={grain ?? (look.dark ? 0.06 : 0.045)}
        blend={look.dark ? "soft-light" : "overlay"}
      />
    </div>
  );
};
