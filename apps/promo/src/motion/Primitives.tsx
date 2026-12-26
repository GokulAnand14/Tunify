import React from "react";
import { useCurrentFrame } from "remotion";
import { FONTS, PALETTE } from "../tokens";
import { EASE, mix, ramp } from "./Polish";

export interface BlurWordSpec {
  text: string;
  start: number;
  dur?: number;
  color?: string;
  italic?: boolean;
  font?: "display" | "serif" | "mono";
  scale?: number;
  track?: [number, number];
}

/**
 * Editorial BlurSlide word reveal with dynamic font-pairing per word:
 * Space Grotesk bold display + Instrument Serif expressive italic + JetBrains Mono.
 */
export const BlurWords: React.FC<{
  words: BlurWordSpec[];
  dy?: number;
  blur?: number;
  gap?: number;
  fontSize?: number;
  fontWeight?: number;
  color?: string;
  center?: boolean;
}> = ({
  words,
  dy = 30,
  blur = 14,
  gap = 26,
  fontSize = 112,
  fontWeight = 700,
  color = PALETTE.paperInk,
  center = true,
}) => {
  const frame = useCurrentFrame();
  return (
    <div
      style={{
        display: "flex",
        flexWrap: "wrap",
        justifyContent: center ? "center" : "flex-start",
        alignItems: "baseline",
        columnGap: gap,
        rowGap: 8,
      }}
    >
      {words.map((w, i) => {
        const p = ramp(frame, w.start, w.dur ?? 26, EASE.out);
        const tr = w.track ? mix(w.track[0], w.track[1], p) : w.font === "serif" ? -0.015 : -0.035;
        const family =
          w.font === "serif"
            ? FONTS.serif
            : w.font === "mono"
              ? FONTS.mono
              : FONTS.display;
        const size = Math.round(fontSize * (w.scale ?? (w.font === "serif" ? 1.12 : 1)));
        const weight = w.font === "serif" ? 400 : fontWeight;
        return (
          <span
            key={i}
            style={{
              display: "inline-block",
              fontFamily: family,
              fontSize: size,
              fontWeight: weight,
              lineHeight: 1.0,
              letterSpacing: `${tr.toFixed(4)}em`,
              fontStyle: w.italic ? "italic" : "normal",
              color: w.color ?? color,
              opacity: p,
              transform: `translateY(${((1 - p) * dy).toFixed(2)}px)`,
              filter: p >= 0.999 ? undefined : `blur(${((1 - p) * blur).toFixed(2)}px)`,
            }}
          >
            {w.text}
          </span>
        );
      })}
    </div>
  );
};

/**
 * Clean 2D Tunify Vinyl Mark + Tonearm.
 */
export const VinylEmblem: React.FC<{
  size?: number;
  spinDeg?: number;
  armDeg?: number;
  energy?: number;
  centerBg?: string;
  ringColor?: string;
}> = ({
  size = 320,
  spinDeg = 0,
  armDeg = 8,
  energy = 0,
  centerBg = PALETTE.paperBg,
  ringColor = PALETTE.crimson,
}) => {
  const glow = 0.22 + energy * 0.45;
  return (
    <div style={{ width: size, height: size, position: "relative" }}>
      <svg
        viewBox="0 0 512 512"
        width={size}
        height={size}
        style={{ overflow: "visible", display: "block" }}
      >
        <defs>
          <radialGradient id="vdisc" cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#1b1d24" />
            <stop offset="68%" stopColor="#090a0d" />
            <stop offset="100%" stopColor="#1d2028" />
          </radialGradient>
          <linearGradient id="vsheen" x1="70" y1="70" x2="440" y2="440" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#ffffff" stopOpacity="0.22" />
            <stop offset="45%" stopColor="#ffffff" stopOpacity="0" />
            <stop offset="100%" stopColor="#ffffff" stopOpacity="0.14" />
          </linearGradient>
        </defs>

        <circle
          cx="256"
          cy="256"
          r={228 + energy * 16}
          fill={ringColor}
          fillOpacity={glow * 0.25}
        />

        <g transform={`rotate(${spinDeg.toFixed(2)} 256 256)`}>
          <circle cx="256" cy="256" r="220" fill="url(#vdisc)" stroke="#050608" strokeWidth="10" />
          <circle cx="256" cy="256" r="220" fill="url(#vsheen)" />
          {[196, 174, 152, 130, 108].map((r, idx) => (
            <circle
              key={r}
              cx="256"
              cy="256"
              r={r}
              fill="none"
              stroke="#ffffff"
              strokeOpacity={idx % 2 === 0 ? 0.11 : 0.06}
              strokeWidth={idx === 1 || idx === 3 ? 2.2 : 1.2}
            />
          ))}
          <line x1="256" y1="54" x2="256" y2="78" stroke={ringColor} strokeWidth="3" strokeOpacity="0.85" />
          <circle cx="256" cy="256" r="82" fill={ringColor} />
          <circle cx="256" cy="256" r="54" fill={centerBg} />
          <circle cx="256" cy="256" r="14" fill="#121316" />
        </g>

        <g transform={`rotate(${armDeg.toFixed(2)} 434 94)`}>
          <circle cx="434" cy="94" r="26" fill="#d1d5db" stroke="#0b0c0f" strokeWidth="6" />
          <path
            d="M434 94 L402 272 L368 318"
            fill="none"
            stroke="#e5e7eb"
            strokeWidth="13"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <rect
            x="342"
            y="306"
            width="36"
            height="54"
            rx="8"
            transform="rotate(34 360 333)"
            fill="#181a20"
            stroke="rgba(255,255,255,0.28)"
            strokeWidth="3"
          />
          <circle cx="353" cy="343" r="6" fill={ringColor} />
        </g>
      </svg>
    </div>
  );
};
