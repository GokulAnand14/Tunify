import React from "react";
import { Grain, Vignette } from "../motion/Polish";
import { VinylEmblem } from "../motion/Primitives";
import { PALETTE } from "../tokens";

/**
 * Minimalist 1280x720 YouTube Thumbnail:
 * Pure Signal Crimson studio gradient + oversized Tunify Vinyl Emblem. Zero text.
 */
export const Thumbnail: React.FC = () => {
  return (
    <div
      style={{
        width: 1280,
        height: 720,
        position: "relative",
        overflow: "hidden",
        background: "radial-gradient(ellipse 78% 78% at 50% 42%, #ff4738 0%, #eb2d1e 48%, #9b1209 100%)",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
      }}
    >
      {/* Subtle overhead studio key light */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          background:
            "radial-gradient(ellipse 56% 52% at 50% 24%, rgba(255, 225, 210, 0.24) 0%, rgba(255, 225, 210, 0) 72%)",
          pointerEvents: "none",
        }}
      />

      {/* Deep ambient contact shadow behind large vinyl icon */}
      <div
        style={{
          position: "relative",
          filter: "drop-shadow(0 36px 64px rgba(18, 2, 1, 0.58)) drop-shadow(0 8px 18px rgba(18, 2, 1, 0.42))",
        }}
      >
        <VinylEmblem
          size={510}
          spinDeg={-18}
          armDeg={4}
          energy={0.25}
          centerBg={PALETTE.paperBg}
          ringColor={PALETTE.crimson}
        />
      </div>

      <Vignette strength={0.34} inner={0.46} color="#180201" />
      <Grain opacity={0.045} step={1} blend="overlay" />
    </div>
  );
};
