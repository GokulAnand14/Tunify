import React from "react";
import { useCurrentFrame } from "remotion";
import { Stage, TUNIFY_LOOKS } from "../motion/Look";
import { EASE, alpha, mix, ramp } from "../motion/Polish";
import { VinylEmblem } from "../motion/Primitives";
import { getFrameEnergy } from "../timeline";
import { FONTS, PALETTE } from "../tokens";

const NOIR = TUNIFY_LOOKS.noir;
const WORD = "tunify";

/**
 * Scene 5 (starts at global f1170 -> f1440, local 0..270):
 * Juicy camera pull-back + spiral lockup + CTA click punch on final chord.
 */
export const Scene5Finale: React.FC = () => {
  const frame = useCurrentFrame(); // local 0..270
  const absFrame = frame + 1170;
  const energy = getFrameEnergy(absFrame);

  const shrinkP = ramp(frame, 4, 60, EASE.smooth);
  const scale = mix(3.8, 1.0, shrinkP);
  const spinDeg = -160 * (1 - shrinkP) + Math.max(0, frame - 64) * 0.75;

  // Juicy camera spiral pull-back into lockup
  const camP = ramp(frame, 0, 95, EASE.out);
  const camScale = mix(1.16, 1.0, camP) + (frame >= 110 && frame < 130 ? 0.025 * Math.sin(ramp(frame, 110, 20, EASE.out) * Math.PI) : 0);
  const camRot = mix(2.8, 0, camP);

  const waveP = ramp(frame, 62, 42, EASE.out);
  const ctaBump =
    frame >= 110 && frame < 126
      ? 1 - 0.06 * Math.sin(((frame - 110) / 16) * Math.PI)
      : 1;

  const shiftP = ramp(frame, 66, 40, EASE.smooth);
  const markX = mix(0, -210, shiftP);

  const tagP = ramp(frame, 92, 26, EASE.out);
  const ctaP = ramp(frame, 100, 26, EASE.out);

  return (
    <div style={{ width: "100%", height: "100%", position: "relative", overflow: "hidden" }}>
      <Stage look={NOIR} keyLight={{ x: 0.5, y: 0.42 }} fill={{ x: 0.5, y: 0.92 }} />

      <div
        style={{
          position: "absolute",
          inset: 0,
          transform: `scale(${camScale.toFixed(4)}) rotate(${camRot.toFixed(2)}deg)`,
        }}
      >
        <div
          style={{
            position: "absolute",
            left: "50%",
            top: "42%",
            transform: "translate(-50%, -50%)",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          {frame >= 62 && waveP < 0.999 && (
            <div
              style={{
                position: "absolute",
                left: markX,
                width: mix(140, 520, waveP),
                height: mix(140, 520, waveP),
                borderRadius: "50%",
                border: `3px solid ${alpha(PALETTE.crimson, (1 - waveP) * 0.75)}`,
                transform: "translate(-50%, -50%)",
                pointerEvents: "none",
              }}
            />
          )}

          <div
            style={{
              transform: `translateX(${markX.toFixed(1)}px) scale(${scale.toFixed(4)})`,
              opacity: ramp(frame, 0, 18, EASE.out),
            }}
          >
            <VinylEmblem size={142} spinDeg={spinDeg} armDeg={6} energy={energy} />
          </div>

          <div
            style={{
              position: "absolute",
              left: "50%",
              marginLeft: -102,
              display: "flex",
              alignItems: "baseline",
              whiteSpace: "nowrap",
            }}
          >
            {WORD.split("").map((ch, i) => {
              const p = ramp(frame, 74 + i * 6, 26, EASE.out);
              const blur = 4 * (1 - p);
              return (
                <span
                  key={i}
                  style={{
                    display: "inline-block",
                    fontFamily: FONTS.display,
                    fontSize: 132,
                    fontWeight: 700,
                    letterSpacing: "-0.04em",
                    color: i === 3 ? PALETTE.crimson : PALETTE.deckText,
                    opacity: p,
                    transform: `translateX(${mix(-18, 0, p).toFixed(1)}px)`,
                    filter: blur > 0.15 ? `blur(${blur.toFixed(2)}px)` : undefined,
                  }}
                >
                  {ch}
                </span>
              );
            })}
          </div>
        </div>

        <div
          style={{
            position: "absolute",
            left: 0,
            right: 0,
            bottom: 168,
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            textAlign: "center",
          }}
        >
          <div
            style={{
              fontFamily: FONTS.sans,
              fontSize: 48,
              fontWeight: 600,
              color: PALETTE.paperBg,
              opacity: tagP,
              transform: `translateY(${mix(18, 0, tagP).toFixed(1)}px)`,
            }}
          >
            Play{" "}
            <span style={{ fontFamily: FONTS.serif, fontStyle: "italic", fontSize: 56, color: PALETTE.crimson }}>
              any music.
            </span>{" "}
            Zero ads.
          </div>

          <div
            style={{
              marginTop: 28,
              padding: "16px 40px",
              borderRadius: 999,
              background: PALETTE.crimson,
              color: "#ffffff",
              fontFamily: FONTS.mono,
              fontSize: 30,
              fontWeight: 700,
              boxShadow: `0 16px 44px ${alpha(PALETTE.crimson, 0.42)}`,
              opacity: ctaP,
              transform: `translateY(${mix(14, 0, ctaP).toFixed(1)}px) scale(${ctaBump.toFixed(4)})`,
            }}
          >
            Windows · Android · github.com/GokulAnand14/Tunify
          </div>
        </div>
      </div>
    </div>
  );
};
