import React from "react";
import { useCurrentFrame } from "remotion";
import { Stage, TUNIFY_LOOKS } from "../motion/Look";
import { EASE, alpha, bezier, mix, ramp, softShadow } from "../motion/Polish";
import { BlurWords } from "../motion/Primitives";
import { getFrameEnergy, getFrameOnset } from "../timeline";
import { FONTS, PALETTE } from "../tokens";

const PAPER = TUNIFY_LOOKS.paper;
const NOIR = TUNIFY_LOOKS.noir;

const QUERY = "Für Elise — Beethoven";
const PLAY_CX = 1442;
const PLAY_CY = 540;
const ZOOM_CURVE = bezier(0.62, 0, 0.86, 0.45);

/**
 * Scene 2 (starts at global f156 -> f600, local 0..444):
 * - Local 0..48: Search pill swoops in with 3D perspective tilt-swing
 * - Global f204 (local 48): Cursor clicks Search Pill, types "Für Elise — Beethoven"
 * - Global f300 (local 144): Cursor clicks Play circle -> Zoom-through iris into Archival Noir
 * - Juicy post-iris camera settle (scale 1.15 -> 1.02 + subtle float tilt) + 3-layer parallax
 */
export const Scene2SearchZoom: React.FC = () => {
  const frame = useCurrentFrame(); // local 0..444
  const absFrame = frame + 156;
  const energy = getFrameEnergy(absFrame);
  const onset = getFrameOnset(absFrame);

  // Juicy pill arrival: 3D tilt-in + subtle push while typing
  const pillDrop = ramp(frame, 8, 34, EASE.snappy);
  const pillTiltX = mix(14, 0, pillDrop);
  const pillTiltY = mix(-7, 0, pillDrop);
  const pillCreep = mix(0.95, 1.05, ramp(frame, 48, 92, EASE.smooth));

  // Pill focus glow when cursor clicks at local 48 (global 204)
  const pillFocus = ramp(frame, 48, 14, EASE.snappy);
  const pillClickBump = frame >= 48 && frame < 60 ? 1 - 0.03 * Math.sin(((frame - 48) / 12) * Math.PI) : 1;

  // Typing local 50..106
  const typedCount = Math.floor(Math.min(1, Math.max(0, (frame - 50) / 56)) * QUERY.length + 1e-6);
  const caretOn = frame >= 48 && frame < 124 && Math.floor(frame / 14) % 2 === 0;

  // Play click at local 144 (global 300) -> zoom through Play circle
  const playClick = frame >= 142 && frame < 154 ? 1 - 0.14 * Math.sin(((frame - 142) / 12) * Math.PI) : 1;
  const zoomU = ramp(frame, 144, 48, ZOOM_CURVE);
  const pillWorldScale = pillClickBump * pillCreep * Math.pow(36, zoomU);
  const pillFade = 1 - ramp(frame, 174, 18, EASE.out);

  // Iris takeover into Noir multiplane stage
  const irisP = ramp(frame, 170, 36, EASE.snappy);
  const irisR = mix(42, 2200, irisP);

  // Juicy post-iris camera settle + dynamic drift
  const settleP = ramp(frame, 176, 52, EASE.out);
  const camSettleScale = mix(1.16, 1.0, settleP) + 0.03 * ramp(frame, 228, 190, EASE.smooth);
  const camSettleRot = mix(-2.4, 0.4, settleP);
  const pDrive = ramp(frame, 180, 230, EASE.smooth);

  return (
    <div style={{ width: "100%", height: "100%", position: "relative", overflow: "hidden" }}>
      {/* Layer A: Studio Paper Search Pill */}
      {frame < 200 && (
        <div style={{ position: "absolute", inset: 0, opacity: pillFade }}>
          <Stage look={PAPER} keyLight={{ x: 0.42, y: 0.25 }} fill={{ x: 0.78, y: 0.85 }} />

          <div
            style={{
              position: "absolute",
              inset: 0,
              transformOrigin: `${PLAY_CX}px ${PLAY_CY}px`,
              transform: `perspective(1400px) rotateX(${pillTiltX.toFixed(2)}deg) rotateY(${pillTiltY.toFixed(2)}deg) scale(${pillWorldScale.toFixed(4)})`,
            }}
          >
            <div
              style={{
                position: "absolute",
                left: 390,
                top: 476,
                width: 1140,
                height: 128,
                borderRadius: 64,
                background: "linear-gradient(180deg, rgba(255,255,255,0.92) 0%, rgba(247,242,231,0.82) 100%)",
                border: `2.5px solid ${pillFocus > 0.5 ? alpha(PALETTE.crimson, 0.55) : "rgba(255,255,255,0.95)"}`,
                boxShadow: softShadow(22, { color: PAPER.shadow, strength: 1.1 }),
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                padding: "0 20px 0 48px",
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 22 }}>
                <svg width={34} height={34} viewBox="0 0 24 24" fill="none">
                  <circle cx="11" cy="11" r="7" stroke={PALETTE.paperInk} strokeWidth="2.4" />
                  <path d="M16.5 16.5L21 21" stroke={PALETTE.paperInk} strokeWidth="2.4" strokeLinecap="round" />
                </svg>

                <span
                  style={{
                    fontFamily: FONTS.sans,
                    fontSize: 46,
                    fontWeight: 600,
                    color: PALETTE.paperInk,
                    letterSpacing: "-0.02em",
                  }}
                >
                  {typedCount > 0 ? (
                    QUERY.slice(0, typedCount)
                  ) : (
                    <span style={{ color: PALETTE.paperMuted, fontWeight: 400 }}>Search any song on YouTube…</span>
                  )}
                  {caretOn && (
                    <span
                      style={{
                        display: "inline-block",
                        width: 3.5,
                        height: 44,
                        background: PALETTE.crimson,
                        verticalAlign: "middle",
                        marginLeft: 4,
                      }}
                    />
                  )}
                </span>
              </div>

              <div
                style={{
                  width: 88,
                  height: 88,
                  borderRadius: "50%",
                  background: PALETTE.crimson,
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  transform: `scale(${playClick.toFixed(3)})`,
                  boxShadow: `0 8px 24px ${alpha(PALETTE.crimson, 0.35)}`,
                }}
              >
                <svg width={32} height={32} viewBox="0 0 24 24" fill="#ffffff">
                  <path d="M8 5.5v13l11-6.5-11-6.5z" />
                </svg>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Layer B: Iris into Archival Noir with Juicy Camera Settle & 3-Layer Parallax */}
      {frame >= 170 && (
        <div
          style={{
            position: "absolute",
            inset: 0,
            clipPath: irisP >= 0.999 ? undefined : `circle(${irisR.toFixed(1)}px at ${PLAY_CX}px ${PLAY_CY}px)`,
          }}
        >
          <Stage look={NOIR} keyLight={{ x: 0.5, y: 0.28 }} fill={{ x: 0.5, y: 0.88 }} />

          <div
            style={{
              position: "absolute",
              inset: 0,
              transform: `scale(${camSettleScale.toFixed(4)}) rotate(${camSettleRot.toFixed(2)}deg)`,
            }}
          >
            {/* Far plane (0.3x parallax drift) */}
            <div
              style={{
                position: "absolute",
                inset: 0,
                transform: `translateX(${mix(55, -55, pDrive).toFixed(1)}px)`,
                pointerEvents: "none",
              }}
            >
              <div
                style={{
                  position: "absolute",
                  left: 110,
                  top: 60,
                  fontFamily: FONTS.serif,
                  fontStyle: "italic",
                  fontSize: 520,
                  lineHeight: 0.9,
                  color: "rgba(242, 239, 233, 0.035)",
                }}
              >
                Play
              </div>
              <div
                style={{
                  position: "absolute",
                  left: "50%",
                  top: "50%",
                  width: 740,
                  height: 740,
                  borderRadius: "50%",
                  border: `2px solid ${alpha(PALETTE.crimson, 0.14 + energy * 0.24)}`,
                  transform: `translate(-50%, -50%) scale(${(0.95 + energy * 0.1).toFixed(4)})`,
                }}
              />
            </div>

            {/* Mid hero plane (0.7x drift) */}
            <div
              style={{
                position: "absolute",
                inset: 0,
                transform: `translateX(${mix(24, -24, pDrive).toFixed(1)}px)`,
                display: "flex",
                flexDirection: "column",
                alignItems: "center",
                justifyContent: "center",
                padding: "0 140px",
                textAlign: "center",
              }}
            >
              <BlurWords
                words={[
                  { text: "Play", start: 190, dur: 24 },
                  { text: "any music", start: 200, dur: 26, font: "serif", italic: true, scale: 1.18 },
                  { text: "from", start: 212, dur: 24 },
                  { text: "YouTube.", start: 222, dur: 28, color: PALETTE.crimson },
                ]}
                fontSize={106}
                color={PALETTE.deckText}
                gap={26}
              />

              <div
                style={{
                  marginTop: 38,
                  padding: "16px 42px",
                  borderRadius: 999,
                  background: PALETTE.crimson,
                  boxShadow: `0 18px 50px ${alpha(PALETTE.crimson, 0.42)}`,
                  opacity: ramp(frame, 234, 20, EASE.out),
                  transform: `scale(${mix(0.86, 1.0, ramp(frame, 234, 26, EASE.overshoot)).toFixed(4)})`,
                }}
              >
                <span
                  style={{
                    fontFamily: FONTS.serif,
                    fontStyle: "italic",
                    fontSize: 56,
                    color: "#ffffff",
                    letterSpacing: "-0.01em",
                  }}
                >
                  Zero ads.
                </span>
              </div>

              <div
                style={{
                  marginTop: 48,
                  display: "flex",
                  alignItems: "center",
                  gap: 10,
                  height: 60,
                  opacity: ramp(frame, 240, 26, EASE.out),
                }}
              >
                {Array.from({ length: 26 }, (_, i) => {
                  const wave = 0.55 + 0.45 * Math.sin(absFrame * 0.24 + i * 0.52);
                  const h = Math.max(8, Math.round((0.2 + energy * 0.65 + onset * 0.22) * wave * 60));
                  return (
                    <div
                      key={i}
                      style={{
                        width: 8,
                        height: h,
                        borderRadius: 4,
                        background: i % 6 === 0 ? PALETTE.crimson : alpha(PALETTE.paperBg, 0.8),
                      }}
                    />
                  );
                })}
              </div>
            </div>

            {/* Near foreground floating tags (1.4x parallax drift, soft bokeh) */}
            <div
              style={{
                position: "absolute",
                inset: 0,
                pointerEvents: "none",
                transform: `translateX(${mix(180, -240, pDrive).toFixed(1)}px)`,
              }}
            >
              <div
                style={{
                  position: "absolute",
                  left: 160,
                  top: 160,
                  padding: "10px 22px",
                  borderRadius: 999,
                  background: "rgba(242,239,233,0.08)",
                  border: "1px solid rgba(242,239,233,0.14)",
                  fontFamily: FONTS.mono,
                  fontSize: 22,
                  color: PALETTE.deckMuted,
                  filter: "blur(1.5px)",
                }}
              >
                AD-FREE STREAM
              </div>
              <div
                style={{
                  position: "absolute",
                  right: 140,
                  bottom: 130,
                  padding: "10px 22px",
                  borderRadius: 999,
                  background: alpha(PALETTE.crimson, 0.16),
                  border: `1px solid ${alpha(PALETTE.crimson, 0.3)}`,
                  fontFamily: FONTS.mono,
                  fontSize: 22,
                  color: PALETTE.paperBg,
                  filter: "blur(1.2px)",
                }}
              >
                INSTANT PLAY
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
