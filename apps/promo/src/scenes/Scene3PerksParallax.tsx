import React from "react";
import { useCurrentFrame } from "remotion";
import { Stage, TUNIFY_LOOKS } from "../motion/Look";
import { EASE, SpeedBlur, alpha, bezier, mix, ramp, velocity } from "../motion/Polish";
import { BlurWords } from "../motion/Primitives";
import { InkBleedMask } from "../motion/Transitions";
import { FONTS, PALETTE } from "../tokens";

const PAPER = TUNIFY_LOOKS.paper;
const DRIVE_EASE = bezier(0.45, 0, 0.18, 1);

const LYRIC_LINES = [
  "E5 · D#5 · E5 · B4 · D5 · C5",
  "Just the melody. Right on cue.",
  "A4 · C4 · E4 · A4 · B4",
];

/**
 * Scene 3 (starts at global f552 -> f852, local 0..300):
 * - InkBleedMask blooms organically from cursor click
 * - Juicy dynamic bank/tilt during whip pan + micro-zoom punch on skip knob click (local 138)
 */
export const Scene3PerksParallax: React.FC = () => {
  const frame = useCurrentFrame(); // local 0..300

  const driveAt = (f: number) => 1920 * ramp(f, 100, 42, EASE.snappy);
  const drive = driveAt(frame);
  const vx = -velocity(driveAt, frame);
  const drift = 90 * ramp(frame, 18, 260, DRIVE_EASE);

  // Juicy camera bank during whip + zoom punch when cursor clicks skip knob (local 138)
  const whipBank = Math.sin(ramp(frame, 100, 42, EASE.linear) * Math.PI) * -2.6;
  const skipKick =
    frame >= 138 && frame < 164
      ? Math.sin(ramp(frame, 138, 26, EASE.out) * Math.PI) * 0.045
      : 0;
  const camScale = mix(0.98, 1.03, ramp(frame, 18, 260, EASE.smooth)) + skipKick;

  const skipP = ramp(frame, 138, 32, EASE.snappy);

  const paperScene = (
    <div style={{ position: "absolute", inset: 0 }}>
      <Stage look={PAPER} keyLight={{ x: 0.4, y: 0.2 }} fill={{ x: 0.85, y: 0.88 }} />

      <div
        style={{
          position: "absolute",
          inset: 0,
          transform: `scale(${camScale.toFixed(4)}) rotate(${whipBank.toFixed(2)}deg)`,
        }}
      >
        {/* Far parallax plane (0.35x) */}
        <div
          style={{
            position: "absolute",
            inset: 0,
            transform: `translateX(${(-(drive * 0.35 + drift * 0.35)).toFixed(1)}px)`,
            pointerEvents: "none",
          }}
        >
          <div
            style={{
              position: "absolute",
              left: 160,
              top: 120,
              fontFamily: FONTS.serif,
              fontStyle: "italic",
              fontSize: 420,
              color: "rgba(20, 21, 24, 0.04)",
            }}
          >
            Lyrics
          </div>
          <div
            style={{
              position: "absolute",
              left: 1240,
              top: 120,
              fontFamily: FONTS.serif,
              fontStyle: "italic",
              fontSize: 420,
              color: "rgba(235, 50, 35, 0.045)",
            }}
          >
            Skip
          </div>
        </div>

        {/* Mid hero plane */}
        <SpeedBlur vx={vx} amount={0.34} max={28}>
          <div
            style={{
              position: "absolute",
              inset: 0,
              transform: `translateX(${(-drive).toFixed(1)}px)`,
            }}
          >
            {/* Beat A: Synced lyrics */}
            <div
              style={{
                position: "absolute",
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                display: "flex",
                flexDirection: "column",
                alignItems: "center",
                justifyContent: "center",
                gap: 40,
              }}
            >
              <BlurWords
                words={[
                  { text: "Synced", start: 4, dur: 22 },
                  {
                    text: "lyrics.",
                    start: 12,
                    dur: 24,
                    font: "serif",
                    italic: true,
                    color: PALETTE.crimson,
                    scale: 1.2,
                  },
                ]}
                fontSize={122}
                color={PALETTE.paperInk}
                gap={28}
              />

              <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 16 }}>
                {LYRIC_LINES.map((line, i) => {
                  const isMid = i === 1;
                  const p = ramp(frame, 18 + i * 7, 20, EASE.out);
                  return (
                    <div
                      key={line}
                      style={{
                        fontFamily: isMid ? FONTS.serif : FONTS.mono,
                        fontStyle: isMid ? "italic" : "normal",
                        fontSize: isMid ? 52 : 28,
                        fontWeight: isMid ? 400 : 500,
                        color: isMid ? PALETTE.crimson : PALETTE.paperMuted,
                        opacity: p * (isMid ? 1 : 0.58),
                        transform: `translateY(${mix(16, 0, p).toFixed(1)}px)`,
                      }}
                    >
                      {line}
                    </div>
                  );
                })}
              </div>
            </div>

            {/* Beat B: Intros skipped */}
            <div
              style={{
                position: "absolute",
                left: 1920,
                top: 0,
                width: 1920,
                height: 1080,
                display: "flex",
                flexDirection: "column",
                alignItems: "center",
                justifyContent: "center",
                gap: 44,
              }}
            >
              <BlurWords
                words={[
                  { text: "Intros", start: 112, dur: 24 },
                  {
                    text: "skipped.",
                    start: 122,
                    dur: 26,
                    font: "serif",
                    italic: true,
                    color: PALETTE.crimson,
                    scale: 1.2,
                  },
                ]}
                fontSize={122}
                color={PALETTE.paperInk}
                gap={28}
              />

              <div
                style={{
                  width: 680,
                  height: 18,
                  borderRadius: 999,
                  background: "rgba(20, 21, 24, 0.12)",
                  position: "relative",
                  overflow: "visible",
                  opacity: ramp(frame, 126, 18, EASE.out),
                }}
              >
                <div
                  style={{
                    position: "absolute",
                    left: 0,
                    top: 0,
                    bottom: 0,
                    width: 210,
                    borderRadius: "999px 0 0 999px",
                    background: alpha(PALETTE.crimson, 0.25),
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: mix(24, 218, skipP),
                    top: 0,
                    bottom: 0,
                    width: mix(140, 445, skipP),
                    borderRadius: 999,
                    background: PALETTE.crimson,
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: mix(164, 650, skipP),
                    top: "50%",
                    width: 30,
                    height: 30,
                    borderRadius: "50%",
                    background: PALETTE.paperInk,
                    border: "4px solid #ffffff",
                    transform: "translate(-50%, -50%)",
                    boxShadow: "0 4px 12px rgba(0,0,0,0.25)",
                  }}
                />
              </div>

              <div
                style={{
                  fontFamily: FONTS.mono,
                  fontSize: 24,
                  color: skipP > 0.3 ? PALETTE.crimson : PALETTE.paperMuted,
                  fontWeight: 700,
                  opacity: ramp(frame, 134, 18, EASE.out),
                }}
              >
                {skipP > 0.3 ? "AUTO-SKIPPED INTRO & SPONSORS" : "SKIPPING INTRO…"}
              </div>
            </div>
          </div>
        </SpeedBlur>

        {/* Near foreground bokeh pills (1.4x parallax) */}
        <div
          style={{
            position: "absolute",
            inset: 0,
            pointerEvents: "none",
            transform: `translateX(${(-(drive * 1.35 + drift * 1.4)).toFixed(1)}px)`,
          }}
        >
          <div
            style={{
              position: "absolute",
              left: 1460,
              top: 210,
              width: 34,
              height: 34,
              borderRadius: "50%",
              background: alpha(PALETTE.crimson, 0.25),
              filter: "blur(2px)",
            }}
          />
          <div
            style={{
              position: "absolute",
              left: 2220,
              bottom: 180,
              padding: "10px 24px",
              borderRadius: 999,
              background: alpha(PALETTE.paperInk, 0.08),
              fontFamily: FONTS.mono,
              fontSize: 22,
              color: PALETTE.paperInk,
              filter: "blur(1.4px)",
            }}
          >
            PURE MUSIC
          </div>
        </div>
      </div>
    </div>
  );

  return (
    <div style={{ width: "100%", height: "100%", position: "relative", overflow: "hidden" }}>
      <InkBleedMask startFrame={0} durationFrames={42} cx={880} cy={480} inkColor={PALETTE.crimson}>
        {paperScene}
      </InkBleedMask>
    </div>
  );
};
