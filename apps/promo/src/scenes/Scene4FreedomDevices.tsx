import React from "react";
import { useCurrentFrame } from "remotion";
import { Stage, TUNIFY_LOOKS } from "../motion/Look";
import { EASE, alpha, mix, ramp, softShadow } from "../motion/Polish";
import { BlurWords } from "../motion/Primitives";
import { PaperCutSplit } from "../motion/Transitions";
import { getFrameEnergy } from "../timeline";
import { FONTS, PALETTE } from "../tokens";

const PAPER = TUNIFY_LOOKS.paper;
const NOIR = TUNIFY_LOOKS.noir;

/**
 * Scene 4 (starts at global f830 -> f1190, local 0..360):
 * Juicy 3D crane tilt-ins on Beat A ("Saved offline"), Beat B ("Zero tracking."),
 * and heroic low-angle perspective push on Beat C ("Windows & Android.").
 */
export const Scene4FreedomDevices: React.FC = () => {
  const frame = useCurrentFrame(); // local 0..360
  const absFrame = frame + 830;
  const energy = getFrameEnergy(absFrame);

  // Global f876 = local 46: cursor clicks download circle!
  const checkDraw = ramp(frame, 46, 32, EASE.out);
  const badgePop =
    frame >= 46 ? 1 + 0.14 * Math.sin(ramp(frame, 46, 22, EASE.out) * Math.PI) : 1;

  // Juicy camera Beat A
  const aTiltX = mix(11, 0, ramp(frame, 0, 34, EASE.out));
  const aScale = mix(0.94, 1.03, ramp(frame, 0, 130, EASE.smooth)) + (frame >= 46 && frame < 68 ? 0.03 * Math.sin(ramp(frame, 46, 22, EASE.out) * Math.PI) : 0);

  // Vertical parallax roll Beat A -> Beat B (local 130..164)
  const rollP = ramp(frame, 130, 34, EASE.snappy);
  const rollY = mix(0, -1080, rollP);
  const bSettle = mix(1.09, 1.0, ramp(frame, 146, 40, EASE.out));

  // Heroic low-angle push on Beat C (Devices)
  const cPush = ramp(frame, 240, 110, EASE.out);
  const cTiltX = mix(10, 0, ramp(frame, 240, 44, EASE.out));
  const cTiltY = mix(-6, 1.5, cPush);
  const cScale = mix(0.92, 1.05, cPush);

  const deskIn = ramp(frame, 252, 28, EASE.snappy);
  const phoneIn = ramp(frame, 266, 28, EASE.snappy);

  const layerAandB = (
    <div style={{ position: "absolute", inset: 0 }}>
      {/* Beat A: Studio Paper — Saved offline */}
      {frame < 168 && (
        <div
          style={{
            position: "absolute",
            inset: 0,
            transform: `translateY(${rollY.toFixed(1)}px)`,
          }}
        >
          <Stage look={PAPER} keyLight={{ x: 0.48, y: 0.28 }} fill={{ x: 0.8, y: 0.88 }} />

          <div
            style={{
              position: "absolute",
              inset: 0,
              transform: `perspective(1400px) rotateX(${aTiltX.toFixed(2)}deg) scale(${aScale.toFixed(4)})`,
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              justifyContent: "center",
              gap: 40,
            }}
          >
            <div
              style={{
                width: 148,
                height: 148,
                borderRadius: "50%",
                background: PALETTE.paperInk,
                display: "flex",
                alignItems: "center",
                justifyContent: "center",
                boxShadow: softShadow(18, { color: PAPER.shadow, strength: 1.0 }),
                transform: `scale(${badgePop.toFixed(4)})`,
              }}
            >
              <svg width={64} height={64} viewBox="0 0 24 24" fill="none">
                <path
                  d="M12 4v11m0 0l-4.5-4.5M12 15l4.5-4.5"
                  stroke={PALETTE.crimson}
                  strokeWidth="2.6"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  strokeDasharray="40"
                  strokeDashoffset={(1 - checkDraw) * 40}
                />
                <path
                  d="M5 19h14"
                  stroke={PALETTE.paperBg}
                  strokeWidth="2.6"
                  strokeLinecap="round"
                  strokeDasharray="20"
                  strokeDashoffset={(1 - checkDraw) * 20}
                />
              </svg>
            </div>

            <BlurWords
              words={[
                { text: "Saved", start: 18, dur: 22 },
                {
                  text: "offline",
                  start: 26,
                  dur: 24,
                  font: "serif",
                  italic: true,
                  color: PALETTE.crimson,
                  scale: 1.2,
                },
                { text: "as", start: 34, dur: 20 },
                { text: "you", start: 40, dur: 20 },
                { text: "listen.", start: 46, dur: 24 },
              ]}
              fontSize={106}
              color={PALETTE.paperInk}
              gap={24}
            />
          </div>
        </div>
      )}

      {/* Beat B: Archival Noir — Zero tracking */}
      {frame >= 126 && (
        <div
          style={{
            position: "absolute",
            inset: 0,
            transform: `translateY(${(rollY + 1080).toFixed(1)}px)`,
          }}
        >
          <Stage look={NOIR} keyLight={{ x: 0.5, y: 0.26 }} fill={{ x: 0.5, y: 0.85 }} />

          <div
            style={{
              position: "absolute",
              inset: 0,
              transform: `scale(${bSettle.toFixed(4)})`,
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              justifyContent: "center",
              gap: 34,
            }}
          >
            <div
              style={{
                width: 140,
                height: 140,
                borderRadius: "50%",
                border: `4px solid ${PALETTE.crimson}`,
                display: "flex",
                alignItems: "center",
                justifyContent: "center",
                boxShadow: `0 0 ${24 + energy * 28}px ${alpha(PALETTE.crimson, 0.35)}`,
              }}
            >
              <svg width={56} height={56} viewBox="0 0 24 24" fill="none">
                <path
                  d="M12 3l7 3v5c0 4.5-3 8.4-7 9.8-4-1.4-7-5.3-7-9.8V6l7-3z"
                  stroke={PALETTE.paperBg}
                  strokeWidth="2.2"
                  strokeLinejoin="round"
                />
                <path
                  d="M9 12l2 2 4-4"
                  stroke={PALETTE.crimson}
                  strokeWidth="2.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </div>

            <BlurWords
              words={[
                {
                  text: "Zero",
                  start: 152,
                  dur: 22,
                  font: "serif",
                  italic: true,
                  color: PALETTE.crimson,
                  scale: 1.2,
                },
                { text: "tracking.", start: 162, dur: 26 },
              ]}
              fontSize={120}
              color={PALETTE.deckText}
              gap={28}
            />

            <div
              style={{
                fontFamily: FONTS.sans,
                fontSize: 36,
                fontWeight: 500,
                color: PALETTE.deckMuted,
                opacity: ramp(frame, 180, 22, EASE.out),
              }}
            >
              No accounts. Everything stays yours.
            </div>
          </div>
        </div>
      )}
    </div>
  );

  const layerC = (
    <div style={{ position: "absolute", inset: 0 }}>
      <Stage look={PAPER} keyLight={{ x: 0.42, y: 0.22 }} fill={{ x: 0.85, y: 0.88 }} />

      {/* Far parallax ghost text */}
      <div
        style={{
          position: "absolute",
          left: 110,
          top: 90,
          fontFamily: FONTS.serif,
          fontStyle: "italic",
          fontSize: 380,
          color: "rgba(20, 21, 24, 0.035)",
          transform: `translateX(${mix(35, -35, cPush).toFixed(1)}px)`,
          pointerEvents: "none",
        }}
      >
        Everywhere
      </div>

      {/* Heroic 3D perspective camera on Devices */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          transform: `perspective(1200px) rotateX(${cTiltX.toFixed(2)}deg) rotateY(${cTiltY.toFixed(2)}deg) scale(${cScale.toFixed(4)})`,
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          justifyContent: "center",
          gap: 50,
        }}
      >
        <div style={{ display: "flex", alignItems: "flex-end", gap: 42 }}>
          <div
            style={{
              width: 460,
              height: 295,
              borderRadius: 22,
              background: PALETTE.deckBg,
              border: `4px solid ${PALETTE.paperInk}`,
              boxShadow: softShadow(22, { color: PAPER.shadow, strength: 1.0 }),
              position: "relative",
              overflow: "hidden",
              opacity: deskIn,
              transform: `translateY(${mix(48, 0, deskIn).toFixed(1)}px)`,
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            <div
              style={{
                position: "absolute",
                right: -40,
                top: 0,
                bottom: 0,
                width: 210,
                background: PALETTE.paperBg,
                transform: "skewX(-10deg)",
              }}
            />
            <div
              style={{
                width: 108,
                height: 108,
                borderRadius: "50%",
                background: "#0b0c0f",
                border: `8px solid ${PALETTE.crimson}`,
                zIndex: 2,
              }}
            />
          </div>

          <div
            style={{
              width: 154,
              height: 295,
              borderRadius: 28,
              background: PALETTE.crimson,
              border: `5px solid ${PALETTE.paperInk}`,
              boxShadow: softShadow(22, { color: PAPER.shadow, strength: 1.05 }),
              opacity: phoneIn,
              transform: `translateY(${mix(62, 0, phoneIn).toFixed(1)}px)`,
              display: "flex",
              flexDirection: "column",
              alignItems: "center",
              justifyContent: "center",
              gap: 16,
            }}
          >
            <div
              style={{
                width: 68,
                height: 68,
                borderRadius: "50%",
                background: "#121316",
                border: "5px solid #ffffff",
              }}
            />
            <div style={{ display: "flex", gap: 6, height: 22, alignItems: "flex-end" }}>
              {[14, 22, 16, 22, 12].map((h, i) => (
                <div
                  key={i}
                  style={{
                    width: 6,
                    height: Math.round(h * (0.65 + energy * 0.5)),
                    borderRadius: 3,
                    background: "#ffffff",
                  }}
                />
              ))}
            </div>
          </div>
        </div>

        <BlurWords
          words={[
            { text: "Windows", start: 274, dur: 24 },
            {
              text: "&",
              start: 282,
              dur: 22,
              font: "serif",
              italic: true,
              color: PALETTE.crimson,
              scale: 1.25,
            },
            { text: "Android.", start: 290, dur: 26 },
          ]}
          fontSize={106}
          color={PALETTE.paperInk}
          gap={26}
        />
      </div>
    </div>
  );

  return (
    <div style={{ width: "100%", height: "100%", position: "relative", overflow: "hidden" }}>
      <PaperCutSplit crackFrame={224} oldLayer={layerAandB} newLayer={layerC} seamColor={PALETTE.crimson} />
    </div>
  );
};
