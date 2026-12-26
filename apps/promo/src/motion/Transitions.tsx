import React, { useId } from "react";
import { Easing, interpolate, useCurrentFrame } from "remotion";
import { PALETTE } from "../tokens";
import { EASE, SpeedBlur, alpha, bezier, mix, ramp, velocity } from "./Polish";

const SLIDE_EASE = bezier(0.42, 0, 0.8, 0.25);

/**
 * Paper-Cut / Barn-Door Split Peel (adapted from video-shotcraft BarnDoorSplit):
 * A glowing hairline cracks down the seam, opens slightly in anticipation, then
 * both paper/noir slabs accelerate outward with horizontal SpeedBlur.
 */
export const PaperCutSplit: React.FC<{
  /** Frame relative to parent Sequence when the hairline crack starts. */
  crackFrame: number;
  /** Old layer split into left/right halves. */
  oldLayer: React.ReactNode;
  /** New incoming layer revealed behind the seam (optional if already rendered underneath). */
  newLayer?: React.ReactNode;
  seamColor?: string;
}> = ({ crackFrame, oldLayer, newLayer, seamColor = PALETTE.crimson }) => {
  const frame = useCurrentFrame();
  const crackP = ramp(frame, crackFrame, 12, EASE.snappy);
  const gapAt = (f: number) => 22 * ramp(f, crackFrame + 10, 10, EASE.exit);
  const slideAt = (f: number) => 1060 * ramp(f, crackFrame + 18, 26, SLIDE_EASE);
  const doorAt = (f: number) => gapAt(f) / 2 + slideAt(f);

  const dx = doorAt(frame);
  const vx = velocity(doorAt, frame);
  const newScale = mix(1.07, 1.0, ramp(frame, crackFrame + 18, 32, EASE.snappy));
  const settled = frame >= crackFrame + 46;

  if (settled) {
    return newLayer ? (
      <div style={{ position: "absolute", inset: 0, transform: `scale(${newScale.toFixed(4)})` }}>
        {newLayer}
      </div>
    ) : null;
  }

  return (
    <div style={{ position: "absolute", inset: 0, overflow: "hidden" }}>
      {/* Incoming layer (if provided) */}
      {newLayer && (
        <div style={{ position: "absolute", inset: 0, transform: `scale(${newScale.toFixed(4)})` }}>
          {newLayer}
        </div>
      )}

      {/* Left & Right paper-cut halves */}
      <SpeedBlur vx={vx} amount={0.38} max={30}>
        {/* Left half */}
        <div
          style={{
            position: "absolute",
            inset: 0,
            clipPath: "inset(0 50% 0 0)",
            transform: `translateX(${(-dx).toFixed(1)}px)`,
            filter: "drop-shadow(10px 0 28px rgba(0,0,0,0.42))",
          }}
        >
          {oldLayer}
          <div
            style={{
              position: "absolute",
              right: "50%",
              top: 0,
              bottom: 0,
              width: 4,
              background: seamColor,
              opacity: crackP,
            }}
          />
        </div>

        {/* Right half */}
        <div
          style={{
            position: "absolute",
            inset: 0,
            clipPath: "inset(0 0 0 50%)",
            transform: `translateX(${dx.toFixed(1)}px)`,
            filter: "drop-shadow(-10px 0 28px rgba(0,0,0,0.42))",
          }}
        >
          {oldLayer}
          <div
            style={{
              position: "absolute",
              left: "50%",
              top: 0,
              bottom: 0,
              width: 4,
              background: seamColor,
              opacity: crackP,
            }}
          />
        </div>
      </SpeedBlur>

      {/* Center glowing hairline crack before doors separate */}
      {frame >= crackFrame && frame < crackFrame + 18 && (
        <div
          style={{
            position: "absolute",
            left: "50%",
            top: "50%",
            width: 4,
            height: 1080 * crackP,
            transform: "translate(-50%, -50%)",
            background: seamColor,
            boxShadow: `0 0 24px ${alpha(seamColor, 0.85)}`,
          }}
        />
      )}
    </div>
  );
};

/**
 * Organic Ink-Bleed Reveal (adapted from video-shotcraft InkBleedReveal):
 * Displaced SVG turbulence ink mask expands organically from (cx, cy), with
 * a deep crimson/ink fringe leading the incoming scene, then drops the mask once full.
 */
export const InkBleedMask: React.FC<{
  startFrame: number;
  durationFrames?: number;
  cx?: number;
  cy?: number;
  inkColor?: string;
  children: React.ReactNode;
}> = ({
  startFrame,
  durationFrames = 44,
  cx = 880,
  cy = 480,
  inkColor = PALETTE.crimson,
  children,
}) => {
  const frame = useCurrentFrame();
  const uid = useId().replace(/[^a-zA-Z0-9]/g, "");
  const bleedId = `ib-${uid}`;
  const featherId = `if-${uid}`;
  const maskNew = `imn-${uid}`;
  const maskInk = `imi-${uid}`;

  const local = frame - startFrame;
  if (local < 0) return null;
  if (local >= durationFrames) {
    return <div style={{ position: "absolute", inset: 0 }}>{children}</div>;
  }

  const baseR = interpolate(local, [0, durationFrames], [0, 1520], {
    easing: Easing.out(Easing.quad),
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const wobbleEnv = interpolate(local, [durationFrames * 0.65, durationFrames], [1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const r = Math.max(0, baseR * (1 + 0.08 * Math.sin(local * 0.45) * wobbleEnv));
  const lead = 24 + 24 * Math.sin((Math.PI * local) / durationFrames);
  const rInk = r > 1 ? r + lead : 0;
  const dispScale = interpolate(local, [0, durationFrames], [55, 145], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const develop = mix(1.04, 1.0, ramp(local, 0, durationFrames, EASE.out));

  return (
    <div style={{ position: "absolute", inset: 0, overflow: "hidden" }}>
      <svg width={1920} height={1080} style={{ position: "absolute", inset: 0 }}>
        <defs>
          <filter id={bleedId} x="-25%" y="-25%" width="150%" height="150%">
            <feTurbulence type="fractalNoise" baseFrequency="0.02" numOctaves="3" seed="7" result="n" />
            <feDisplacementMap in="SourceGraphic" in2="n" scale={dispScale} xChannelSelector="R" yChannelSelector="G" />
          </filter>
          <filter id={featherId} x="-35%" y="-35%" width="170%" height="170%">
            <feTurbulence type="fractalNoise" baseFrequency="0.02" numOctaves="3" seed="7" result="n" />
            <feDisplacementMap in="SourceGraphic" in2="n" scale={dispScale * 1.1} xChannelSelector="R" yChannelSelector="G" result="d" />
            <feGaussianBlur in="d" stdDeviation="14" />
          </filter>
          <mask id={maskInk}>
            <rect width="1920" height="1080" fill="black" />
            <circle cx={cx} cy={cy} r={rInk} fill="white" filter={`url(#${featherId})`} />
          </mask>
          <mask id={maskNew}>
            <rect width="1920" height="1080" fill="black" />
            <circle cx={cx} cy={cy} r={r} fill="white" filter={`url(#${bleedId})`} />
          </mask>
        </defs>

        {/* Leading organic ink/crimson fringe */}
        <rect width="1920" height="1080" fill={inkColor} mask={`url(#${maskInk})`} opacity={0.92} />

        {/* Revealed incoming scene inside ink mask */}
        <foreignObject width="1920" height="1080" mask={`url(#${maskNew})`}>
          <div
            style={{
              width: 1920,
              height: 1080,
              transform: `scale(${develop.toFixed(4)})`,
              transformOrigin: `${cx}px ${cy}px`,
            }}
          >
            {children}
          </div>
        </foreignObject>
      </svg>
    </div>
  );
};
