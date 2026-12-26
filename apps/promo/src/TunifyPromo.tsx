import React from "react";
import { Audio, Sequence, staticFile } from "remotion";
import { MacCursor } from "./motion/MacCursor";
import { PaperCutSplit } from "./motion/Transitions";
import { Scene1Hook } from "./scenes/Scene1Hook";
import { Scene2SearchZoom } from "./scenes/Scene2SearchZoom";
import { Scene3PerksParallax } from "./scenes/Scene3PerksParallax";
import { Scene4FreedomDevices } from "./scenes/Scene4FreedomDevices";
import { Scene5Finale } from "./scenes/Scene5Finale";

export const TunifyPromo: React.FC = () => {
  return (
    <div style={{ width: "100%", height: "100%", position: "relative", background: "#121316" }}>
      <Audio src={staticFile("audio/tunify_fur_elise_24s.wav")} />

      {/* Base Layer for Scene 2 starts at f156 so it is ALREADY visible inside the PaperCut crack! */}
      <Sequence from={156} durationInFrames={444}>
        <Scene2SearchZoom />
      </Sequence>

      {/* Scene 1 renders ON TOP of Scene 2 and physically cracks & peels open f146..f192 */}
      <Sequence from={0} durationInFrames={196}>
        <PaperCutSplit crackFrame={146} oldLayer={<Scene1Hook />} />
      </Sequence>

      {/* 552 -> 852: Scene 3 Ink-Bleed Reveal -> Synced Lyrics & Intros Skipped */}
      <Sequence from={552} durationInFrames={300}>
        <Scene3PerksParallax />
      </Sequence>

      {/* 830 -> 1190: Scene 4 Offline -> Zero Tracking -> Devices */}
      <Sequence from={830} durationInFrames={360}>
        <Scene4FreedomDevices />
      </Sequence>

      {/* 1170 -> 1440: Scene 5 Lockup Finale */}
      <Sequence from={1170} durationInFrames={270}>
        <Scene5Finale />
      </Sequence>

      {/* Continuous macOS cursor interacting across the entire 24s */}
      <MacCursor />
    </div>
  );
};
