import React from "react";
import { useCurrentFrame } from "remotion";
import { Stage, TUNIFY_LOOKS } from "../motion/Look";
import { EASE, SpeedBlur, alpha, mix, ramp, velocity } from "../motion/Polish";
import { BlurWords, VinylEmblem } from "../motion/Primitives";
import { FONTS, PALETTE } from "../tokens";

const PAPER = TUNIFY_LOOKS.paper;
const NOIR = TUNIFY_LOOKS.noir;
const CRIMSON = TUNIFY_LOOKS.crimson;

const LYRIC_LINES = [
  "E5 · D#5 · E5 · B4 · D5 · C5",
  "Just the melody. Right on cue.",
  "A4 · C4 · E4 · A4 · B4",
];

/**
 * Scene 3 (13.00s -> 21.00s, 480f):
 * - f0..f130:  "Synced lyrics." (BlurSlide + minimal 3-line lyric pulse)
 * - f122..f260: WhipBrake -> "Intros skipped." + timeline skip pill
 * - f256..f480: PaletteThemeRipple sweeping Paper -> Noir -> Crimson ("Three moods.")
 */
export const Scene3PerksRipple: React.FC = () => {
  const frame = useCurrentFrame(); // 0..480

  // Whip between Beat A (0..130) and Beat B (125..260)
  const whipX = (f: number) => mix(0, -1920, ramp(f, 118, 34, EASE.snappy));
  const vx = velocity(whipX, frame);

  // Skip animation inside Beat B
  const skipP = ramp(frame, 168, 38, EASE.snappy);

  // PaletteThemeRipple timings inside Beat C (255..480)
  const rippleNoir = ramp(frame, 292, 46, EASE.out);
  const rippleCrimson = ramp(frame, 368, 46, EASE.out);
  const activeMoodIdx = frame < 305 ? 0 : frame < 380 ? 1 : 2;
  const moodNames = ["Studio Paper", "Archival Noir", "Signal Crimson"];

  const renderMoodLayer = (
    look: typeof PAPER | typeof NOIR | typeof CRIMSON,
    centerBg: string,
    ringColor: string,
    textColor: string,
    accentWordColor: string
  ) => (
    <div style={{ position: "absolute", inset: 0 }}>
      <Stage look={look} keyLight={{ x: 0.5, y: 0.28 }} fill={{ x: 0.8, y: 0.9 }} />
      <div
        style={{
          position: "absolute",
          inset: 0,
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          justifyContent: "center",
          gap: 34,
        }}
      >
        <VinylEmblem
          size={240}
          spinDeg={frame * 1.1}
          armDeg={7}
          energy={0.3}
          centerBg={centerBg}
          ringColor={ringColor}
        />

        <div
          style={{
            fontFamily: FONTS.display,
            fontSize: 110,
            fontWeight: 800,
            letterSpacing: "-0.035em",
            color: textColor,
            lineHeight: 1.0,
          }}
        >
          Three <span style={{ color: accentWordColor }}>moods.</span>
        </div>

        <div style={{ display: "flex", gap: 18 }}>
          {moodNames.map((name, i) => (
            <div
              key={name}
              style={{
                padding: "12px 26px",
                borderRadius: 999,
                fontFamily: FONTS.sans,
                fontSize: 30,
                fontWeight: 700,
                background: i === activeMoodIdx ? ringColor : "rgba(128,128,128,0.14)",
                color: i === activeMoodIdx ? (activeMoodIdx === 2 ? "#ffffff" : "#ffffff") : textColor,
                opacity: i === activeMoodIdx ? 1 : 0.55,
              }}
            >
              {name}
            </div>
          ))}
        </div>
      </div>
    </div>
  );

  return (
    <div style={{ width: "100%", height: "100%", position: "relative", overflow: "hidden" }}>
      {/* Parts A & B on Studio Paper */}
      {frame < 268 && (
        <div style={{ position: "absolute", inset: 0 }}>
          <Stage look={PAPER} keyLight={{ x: 0.4, y: 0.22 }} fill={{ x: 0.85, y: 0.88 }} />

          {/* Beat A: Synced lyrics */}
          <SpeedBlur vx={vx} amount={0.34} max={28}>
            <div
              style={{
                position: "absolute",
                inset: 0,
                transform: `translateX(${whipX(frame).toFixed(1)}px)`,
                display: "flex",
                flexDirection: "column",
                alignItems: "center",
                justifyContent: "center",
                gap: 44,
              }}
            >
              <BlurWords
                words={[
                  { text: "Synced", start: 6, dur: 28 },
                  { text: "lyrics.", start: 18, dur: 30, color: PALETTE.crimson },
                ]}
                fontSize={128}
                color={PALETTE.paperInk}
                gap={30}
              />

              <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 16 }}>
                {LYRIC_LINES.map((line, i) => {
                  const isMid = i === 1;
                  const p = ramp(frame, 36 + i * 10, 26, EASE.out);
                  return (
                    <div
                      key={line}
                      style={{
                        fontFamily: isMid ? FONTS.sans : FONTS.mono,
                        fontSize: isMid ? 42 : 30,
                        fontWeight: isMid ? 700 : 500,
                        color: isMid ? PALETTE.crimson : PALETTE.paperMuted,
                        opacity: p * (isMid ? 1 : 0.6),
                        transform: `translateY(${mix(18, 0, p).toFixed(1)}px)`,
                      }}
                    >
                      {line}
                    </div>
                  );
                })}
              </div>
            </div>
          </SpeedBlur>

          {/* Beat B: Intros skipped */}
          {frame >= 114 && (
            <SpeedBlur vx={vx} amount={0.34} max={28}>
              <div
                style={{
                  position: "absolute",
                  inset: 0,
                  transform: `translateX(${(whipX(frame) + 1920).toFixed(1)}px)`,
                  display: "flex",
                  flexDirection: "column",
                  alignItems: "center",
                  justifyContent: "center",
                  gap: 44,
                }}
              >
                <BlurWords
                  words={[
                    { text: "Intros", start: 130, dur: 28 },
                    { text: "skipped.", start: 142, dur: 30, color: PALETTE.crimson },
                  ]}
                  fontSize={128}
                  color={PALETTE.paperInk}
                  gap={30}
                />

                {/* Minimal scrub bar showing automatic jump */}
                <div
                  style={{
                    width: 680,
                    height: 16,
                    borderRadius: 999,
                    background: "rgba(20, 21, 24, 0.12)",
                    position: "relative",
                    overflow: "hidden",
                    opacity: ramp(frame, 152, 22, EASE.out),
                  }}
                >
                  {/* Skipped muted intro block */}
                  <div
                    style={{
                      position: "absolute",
                      left: 0,
                      top: 0,
                      bottom: 0,
                      width: 190,
                      background: alpha(PALETTE.crimson, 0.28),
                    }}
                  />
                  {/* Jumping playhead */}
                  <div
                    style={{
                      position: "absolute",
                      left: mix(20, 210, skipP),
                      top: 0,
                      bottom: 0,
                      width: 470 * skipP,
                      borderRadius: 999,
                      background: PALETTE.crimson,
                    }}
                  />
                </div>
              </div>
            </SpeedBlur>
          )}
        </div>
      )}

      {/* Part C: PaletteThemeRipple across Tunify's 3 signature themes */}
      {frame >= 256 && (
        <div
          style={{
            position: "absolute",
            inset: 0,
            opacity: ramp(frame, 256, 16, EASE.out),
          }}
        >
          {/* Base: Studio Paper */}
          {renderMoodLayer(PAPER, PALETTE.paperBg, PALETTE.crimson, PALETTE.paperInk, PALETTE.crimson)}

          {/* Ripple 1: Archival Noir */}
          {rippleNoir > 0 && (
            <div
              style={{
                position: "absolute",
                inset: 0,
                clipPath:
                  rippleNoir >= 0.999
                    ? undefined
                    : `circle(${mix(0, 1280, rippleNoir).toFixed(1)}px at 960px 440px)`,
              }}
            >
              {renderMoodLayer(NOIR, PALETTE.paperBg, PALETTE.crimson, PALETTE.deckText, PALETTE.crimson)}
            </div>
          )}

          {/* Ripple 2: Signal Crimson */}
          {rippleCrimson > 0 && (
            <div
              style={{
                position: "absolute",
                inset: 0,
                clipPath:
                  rippleCrimson >= 0.999
                    ? undefined
                    : `circle(${mix(0, 1280, rippleCrimson).toFixed(1)}px at 960px 440px)`,
              }}
            >
              {renderMoodLayer(CRIMSON, "#ffffff", "#141518", "#ffffff", "#141518")}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
