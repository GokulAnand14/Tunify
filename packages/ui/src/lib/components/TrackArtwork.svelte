<script lang="ts">
  interface Props {
    trackId?: string;
    src?: string;
    alt?: string;
    size?: number;
    rounded?: string;
    className?: string;
  }

  let {
    trackId = "",
    src,
    alt = "",
    size = 40,
    rounded = "6px",
    className = "",
  }: Props = $props();

  let stage = $state<"primary" | "ytimg" | "none">("primary");
  let lastSourceKey = "";

  $effect(() => {
    const key = `${src ?? ""}::${trackId}`;
    if (key !== lastSourceKey) {
      lastSourceKey = key;
      stage = src ? "primary" : trackId ? "ytimg" : "none";
    }
  });

  let resolvedSrc = $derived.by(() => {
    if (stage === "primary" && src) return src;
    if (stage === "ytimg" && trackId) {
      return `https://i.ytimg.com/vi/${encodeURIComponent(trackId)}/hqdefault.jpg`;
    }
    return "";
  });

  function handleError() {
    if (stage === "primary" && trackId) {
      stage = "ytimg";
    } else {
      stage = "none";
    }
  }
</script>

<div
  class={`art-box ${className}`}
  style={`width:${size}px;height:${size}px;border-radius:${rounded};`}
>
  <div class="art-fallback" aria-hidden="true">
    <svg viewBox="0 0 24 24" width="48%" height="48%" fill="none" stroke="currentColor" stroke-width="1.6">
      <circle cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="2.5" />
    </svg>
  </div>
  {#if resolvedSrc}
    <img
      src={resolvedSrc}
      {alt}
      loading="lazy"
      decoding="async"
      referrerpolicy="no-referrer"
      onerror={handleError}
    />
  {/if}
</div>

<style>
  .art-box {
    position: relative;
    overflow: hidden;
    flex-shrink: 0;
    background: #1b1d23;
  }

  img {
    position: relative;
    z-index: 2;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .art-fallback {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: grid;
    place-items: center;
    color: rgba(242, 239, 233, 0.32);
    background: radial-gradient(circle at 35% 30%, #2a2d36, #14161b);
  }
</style>
