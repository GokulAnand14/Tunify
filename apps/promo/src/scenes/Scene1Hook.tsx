import React from "react";
import { interpolate, useCurrentFrame } from "remotion";
import { Stage, TUNIFY_LOOKS } from "../motion/Look";
import { EASE, mix, ramp } from "../motion/Polish";
import { BlurWords, VinylEmblem } from "../motion/Primitives";
import { getFrameEnergy } from "../timeline";
import { FONTS, PALETTE } from "../tokens";

const NOIR = TUNIFY_LOOKS.noir;

/**
 * Scene 1 (0.00s -> 3.00s):
 * Juicy dolly push-in + 3D tilt settle, cursor clicks "ads" at f96 (1.60s)
 * triggering a snappy camera micro-impulse + crimson strike.
 */
export const Scene1Hook: React.FC = () => {
  const frame = useCurrentFrame();
  const energy = getFrameEnergy(frame);

  const armDeg = mix(-22, 6, ramp(frame, 6, 18, EASE.snappy));
  const spinDeg = Math.max(0, frame - 4) * 1.4;

  // Juicy camera: smooth 3D tilt-in + dolly push toward the center + impulse on click f96
  const introTilt = mix(8, 0, ramp(frame, 0, 34, EASE.out));
  const dollyPush = mix(0.96, 1.07, ramp(frame, 0, 155, EASE.smooth));
  const clickKick =
    frame >= 96 && frame < 118
      ? Math.sin(ramp(frame, 96, 22, EASE.out) * Math.PI)
      : 0;
  const camScale = dollyPush + 0.035 * clickKick;
  const camRotZ = -1.6 * clickKick;

  const clickNudge = frame >= 96 ? 1 - 0.06 * (1 - ramp(frame, 96, 14, EASE.overshoot)) : 1;
  const slashP = ramp(frame, 96, 18, EASE.snappy);

  return (
    <div style={{ width: "100%", height: "100%", position: "relative", overflow: "hidden" }}>
      <Stage look={NOIR} keyLight={{ x: 0.5, y: 0.34 }} fill={{ x: 0.5, y: 0.88 }} />

      {/* Far parallax subtle watermark */}
      <div
        style={{
          position: "absolute",
          right: 120,
          top: 90,
          fontFamily: FONTS.serif,
          fontStyle: "italic",
          fontSize: 440,
          lineHeight: 0.9,
          color: "rgba(242, 239, 233, 0.03)",
          transform: `translateY(${(-frame * 0.35).toFixed(1)}px) scale(${mix(1, 1.04, ramp(frame, 0, 155, EASE.smooth)).toFixed(4)})`,
          pointerEvents: "none",
        }}
      >
        01
      </div>

      {/* Camera-rigged foreground */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          transform: `perspective(1400px) rotateX(${introTilt.toFixed(2)}deg) rotateZ(${camRotZ.toFixed(2)}deg) scale(${camScale.toFixed(4)})`,
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          justifyContent: "center",
          gap: 38,
        }}
      >
        <div style={{ transform: `scale(${mix(0.84, 1.0, ramp(frame, 0, 26, EASE.out)).toFixed(4)})` }}>
          <VinylEmblem size={250} spinDeg={spinDeg} armDeg={armDeg} energy={energy} />
        </div>

        <div style={{ position: "relative", textAlign: "center", transform: `scale(${clickNudge.toFixed(4)})` }}>
          <BlurWords
            words={[
              { text: "Tired", start: 18, dur: 22 },
              { text: "of", start: 26, dur: 22 },
              {
                text: "ads",
                start: 34,
                dur: 24,
                font: "serif",
                italic: true,
                color: PALETTE.crimson,
                scale: 1.24,
              },
              { text: "interrupting?", start: 46, dur: 26 },
            ]}
            fontSize={106}
            color={PALETTE.deckText}
            gap={26}
          />

          <div
            style={{
              position: "absolute",
              left: 382,
              top: "52%",
              width: 145,
              height: 8,
              borderRadius: 4,
              background: PALETTE.paperBg,
              transformOrigin: "left center",
              transform: `scaleX(${slashP.toFixed(4)})`,
              opacity: interpolate(slashP, [0, 0.1, 1], [0, 1, 0.95]),
            }}
          />
        </div>

        <div
          style={{
            fontFamily: FONTS.mono,
            fontSize: 24,
            letterSpacing: "0.14em",
            color: PALETTE.deckMuted,
            opacity: ramp(frame, 58, 22, EASE.out),
          }}
        >
          CLICK TO CUT THE NOISE
        </div>
      </div>
    </div>
  );
};
