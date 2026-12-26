import React from "react";
import { useCurrentFrame } from "remotion";
import { PALETTE } from "../tokens";
import { EASE, alpha, mix, ramp } from "./Polish";

export interface CursorWaypoint {
  frame: number;
  x: number;
  y: number;
  /** Optional click pulse starting at this frame. */
  click?: boolean;
  /** Cursor shape while resting at/moving to this waypoint. */
  mode?: "arrow" | "ibeam" | "hand";
}

/**
 * Continuous macOS pointer gliding on smooth curved Bezier arcs across the entire film,
 * clicking interactive words & UI pills right on the audio click foley timestamps.
 */
const WAYPOINTS: CursorWaypoint[] = [
  { frame: 0, x: 1460, y: 880, mode: "arrow" },
  { frame: 48, x: 1080, y: 480, mode: "arrow" }, // rests near vinyl
  { frame: 96, x: 822, y: 632, click: true, mode: "hand" }, // clicks "ads" directly (1.60s)
  { frame: 180, x: 1020, y: 540, mode: "arrow" }, // Paper-cut opens into Search
  { frame: 204, x: 700, y: 540, click: true, mode: "ibeam" }, // clicks Search bar (3.40s)
  { frame: 262, x: 960, y: 540, mode: "ibeam" }, // stays I-beam while typing
  { frame: 300, x: 1442, y: 540, click: true, mode: "hand" }, // clicks Crimson Play button (5.00s)
  { frame: 470, x: 1180, y: 660, mode: "arrow" }, // drifts gently during YouTube beat
  { frame: 552, x: 880, y: 480, click: true, mode: "hand" }, // clicks to drop Ink Bleed (9.20s)
  { frame: 690, x: 786, y: 598, click: true, mode: "hand" }, // clicks Intros skipped knob directly (11.50s)
  { frame: 876, x: 960, y: 430, click: true, mode: "hand" }, // clicks offline download badge (14.60s)
  { frame: 1050, x: 1180, y: 620, mode: "arrow" }, // glides across Zero tracking
  { frame: 1210, x: 1080, y: 780, mode: "arrow" }, // approaches Finale CTA
  { frame: 1280, x: 960, y: 810, click: true, mode: "hand" }, // clicks final CTA pill (21.33s)
  { frame: 1360, x: 1360, y: 860, mode: "arrow" }, // moves politely aside for clean 2s hold
];

function evalCursor(frame: number) {
  let x = WAYPOINTS[0].x;
  let y = WAYPOINTS[0].y;
  let mode: "arrow" | "ibeam" | "hand" = WAYPOINTS[0].mode ?? "arrow";

  for (let i = 1; i < WAYPOINTS.length; i++) {
    const prev = WAYPOINTS[i - 1];
    const curr = WAYPOINTS[i];
    if (frame < prev.frame) break;
    const dur = Math.max(1, curr.frame - prev.frame);
    const u = ramp(frame, prev.frame, dur, EASE.swift);
    const dx = curr.x - prev.x;
    const dy = curr.y - prev.y;
    const len = Math.max(1, Math.hypot(dx, dy));
    // Gentle human arc perpendicular to travel vector
    const bow = Math.sin(Math.PI * u) * Math.min(72, len * 0.14) * (i % 2 === 0 ? 1 : -1);
    const nx = -dy / len;
    const ny = dx / len;
    x = mix(prev.x, curr.x, u) + nx * bow;
    y = mix(prev.y, curr.y, u) + ny * bow;
    if (frame >= prev.frame + dur * 0.35) {
      mode = curr.mode ?? "arrow";
    }
  }

  // Click squash + ripple ring
  let clickScale = 1;
  let rippleP = -1;
  let rippleX = x;
  let rippleY = y;

  for (const wp of WAYPOINTS) {
    if (!wp.click) continue;
    const df = frame - wp.frame;
    if (df >= -3 && df <= 12) {
      const press =
        df < 3
          ? ramp(df, -3, 6, EASE.out)
          : 1 - ramp(df, 3, 9, EASE.overshoot);
      clickScale = 1 - 0.18 * press;
    }
    if (df >= 0 && df <= 26) {
      rippleP = df / 26;
      rippleX = wp.x;
      rippleY = wp.y;
    }
  }

  return { x, y, mode, clickScale, rippleP, rippleX, rippleY };
}

export const MacCursor: React.FC = () => {
  const frame = useCurrentFrame();
  const { x, y, mode, clickScale, rippleP, rippleX, rippleY } = evalCursor(frame);

  // Subtle fade in at f0..f14 and fade out quietly at very end f1400..f1440
  const opacity =
    ramp(frame, 0, 14, EASE.out) * (1 - ramp(frame, 1390, 45, EASE.out));

  if (opacity <= 0.01) return null;

  return (
    <div style={{ position: "absolute", inset: 0, pointerEvents: "none", zIndex: 100, opacity }}>
      {/* Tactile click ripple */}
      {rippleP >= 0 && (
        <div
          style={{
            position: "absolute",
            left: rippleX,
            top: rippleY,
            width: mix(18, 96, EASE.out(rippleP)),
            height: mix(18, 96, EASE.out(rippleP)),
            borderRadius: "50%",
            border: `3px solid ${alpha(PALETTE.crimson, (1 - rippleP) * 0.85)}`,
            transform: "translate(-50%, -50%)",
          }}
        />
      )}

      {/* Crisp macOS Pointer / Hand / I-Beam SVG */}
      <div
        style={{
          position: "absolute",
          left: x,
          top: y,
          transform: `scale(${clickScale.toFixed(3)})`,
          transformOrigin: "4px 4px",
          filter: "drop-shadow(0 6px 14px rgba(0,0,0,0.38))",
        }}
      >
        {mode === "ibeam" ? (
          <svg width={28} height={38} viewBox="0 0 28 38" fill="none">
            <path
              d="M9 4h10M9 34h10M14 4v30"
              stroke="#000000"
              strokeWidth="4.5"
              strokeLinecap="round"
            />
            <path
              d="M9 4h10M9 34h10M14 4v30"
              stroke="#ffffff"
              strokeWidth="2.2"
              strokeLinecap="round"
            />
          </svg>
        ) : mode === "hand" ? (
          <svg width={36} height={40} viewBox="0 0 36 40" fill="none" style={{ marginLeft: -10, marginTop: -2 }}>
            <path
              d="M14 4.5a2.5 2.5 0 0 1 5 0v10.2c.8-.5 1.9-.6 2.9-.2.9.3 1.6 1 1.9 1.8.8-.4 1.9-.4 2.8 0 .9.4 1.5 1.1 1.8 2 .8-.2 1.7 0 2.4.5.8.6 1.3 1.6 1.3 2.7v6.3c0 5.1-3.8 9.2-8.8 9.2h-4.7c-3.1 0-6-1.5-7.7-4l-4.2-6a2.3 2.3 0 0 1 .6-3.2c1-.7 2.4-.5 3.1.4l2.2 2.7V4.5z"
              fill="#ffffff"
              stroke="#121316"
              strokeWidth="2.4"
              strokeLinejoin="round"
            />
          </svg>
        ) : (
          /* Classic macOS crisp arrow cursor */
          <svg width={34} height={40} viewBox="0 0 34 40" fill="none">
            <path
              d="M4 3v27l6.8-6.4 4.8 10.4 4.4-2-4.8-10.3L25 21.5 4 3z"
              fill="#121316"
              stroke="#ffffff"
              strokeWidth="2.6"
              strokeLinejoin="round"
            />
          </svg>
        )}
      </div>
    </div>
  );
};
