import React from "react";
import { Composition, Still } from "remotion";
import { TunifyPromo } from "./TunifyPromo";
import { Thumbnail } from "./scenes/Thumbnail";
import { FPS, HEIGHT, TOTAL_FRAMES, WIDTH } from "./timeline";

export const RemotionRoot: React.FC = () => {
  return (
    <>
      <Composition
        id="TunifyPromo"
        component={TunifyPromo}
        durationInFrames={TOTAL_FRAMES}
        fps={FPS}
        width={WIDTH}
        height={HEIGHT}
      />
      <Still
        id="TunifyThumbnail"
        component={Thumbnail}
        width={1280}
        height={720}
      />
    </>
  );
};
