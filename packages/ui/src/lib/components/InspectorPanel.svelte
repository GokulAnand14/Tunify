<script lang="ts">
  import { AlertTriangle, ArrowLeft, Info, RefreshCw, ShieldCheck, Trash2 } from "lucide-svelte";
  import type { TransparencySnapshot } from "@tunify/shared-types";
  import { formatBytes, formatDuration } from "../format";
  import { getTunifyTransport } from "../bridge";
  import { isMobileRuntime } from "../platform";
  import ConfirmDangerDialog from "./ConfirmDangerDialog.svelte";

  interface Props {
    snapshot?: TransparencySnapshot;
    error?: string;
    cacheMaxMb?: number;
    onRefresh: () => void;
    onClearCache: () => Promise<void> | void;
    onBack?: () => void;
  }

  let { snapshot, error = "", cacheMaxMb = 1024, onRefresh, onClearCache, onBack }: Props = $props();
  const isMobile = isMobileRuntime();
  const isWeb = getTunifyTransport().kind === "web";

  let confirmCacheClear = $state(false);
  let clearing = $state(false);

  let streamStatusLabel = $derived.by(() => {
    if (!snapshot?.active_stream) return "STANDBY";
    return snapshot.active_stream.cached ? "LOCAL CACHE HIT" : "DIRECT STREAM";
  });

  let cacheRatio = $derived.by(() => {
    if (!snapshot) return 0;
    const maxBytes = Math.max(1, cacheMaxMb * 1024 * 1024);
    return Math.min(100, Math.round((snapshot.cache_bytes / maxBytes) * 100));
  });

  async function runClearCache() {
    clearing = true;
    try {
      await onClearCache();
      confirmCacheClear = false;
    } finally {
      clearing = false;
    }
  }
</script>

<section class="studio-inspector">
  <div class="stage-banner">
    <div class="banner-wedge" aria-hidden="true"></div>
    <div class="banner-wm" aria-hidden="true">SIGNAL</div>

    <div class="banner-row">
      <div class="banner-titles">
        <div class="signal-pill mono" class:live={Boolean(snapshot?.active_stream)}>
          <span class="dot"></span>
          <span>{streamStatusLabel}</span>
        </div>
        <h2>Stream Inspector</h2>
      </div>

      <div class="banner-actions">
        <button type="button" class="pill-btn" onclick={onRefresh}>
          <RefreshCw size={13} />
          <span>Refresh</span>
        </button>
        <button
          type="button"
          class="pill-btn danger"
          disabled={!snapshot || snapshot.cached_tracks === 0}
          onclick={() => (confirmCacheClear = true)}
        >
          <Trash2 size={13} />
          <span>Purge Cache</span>
        </button>
        {#if onBack}
          <button type="button" class="pill-btn" onclick={onBack}>
            <ArrowLeft size={13} />
            <span>Deck</span>
          </button>
        {/if}
      </div>
    </div>
  </div>

  {#if snapshot}
    <div class="telemetry-grid">
      <div class="metric-box">
        <span class="metric-tag mono">01 // TRACKS</span>
        <strong class="metric-val mono">{snapshot.cached_tracks}</strong>
        <span class="metric-sub">Audio files cached</span>
      </div>

      <div class="metric-box">
        <span class="metric-tag mono">02 // STORAGE</span>
        <strong class="metric-val mono">{formatBytes(snapshot.cache_bytes)}</strong>
        <div class="cap-bar">
          <div class="cap-fill" style={`width: ${cacheRatio}%`}></div>
        </div>
        <span class="metric-sub mono">{cacheRatio}% of {cacheMaxMb} MB cap</span>
      </div>

      <div class="metric-box">
        <span class="metric-tag mono">03 // SPONSORBLOCK</span>
        <strong class="metric-val mono">{snapshot.sponsor_segments_skipped}</strong>
        <span class="metric-sub">Segments auto-skipped</span>
      </div>

      <div class="metric-box">
        <span class="metric-tag mono">04 // NIM AI</span>
        <strong class="metric-val mono" class:accent={!snapshot.ai_enabled}>
          {snapshot.ai_enabled ? "ONLINE" : "LOCAL"}
        </strong>
        <span class="metric-sub">{snapshot.ai_enabled ? "NVIDIA NIM active" : "Strict local mode"}</span>
      </div>
    </div>

    <div class="studio-card">
      <div class="card-cap">
        <span class="cap-idx mono">SIGNAL PIPELINE</span>
        {#if snapshot.active_stream}
          <span class="cap-badge mono">{snapshot.active_stream.codec.toUpperCase()} · {snapshot.active_stream.bitrate_kbps} KBPS</span>
        {/if}
      </div>

      <div class="pipeline-strip mono">
        <span class="node" class:lit={Boolean(snapshot.active_stream)}>YT INNERTUBE</span>
        <span class="arrow">→</span>
        <span class="node" class:lit={Boolean(snapshot.active_stream)}>LOCAL PROXY</span>
        <span class="arrow">→</span>
        <span class="node" class:lit={Boolean(snapshot.active_stream?.cached)}>LOCAL CACHE</span>
        <span class="arrow">→</span>
        <span class="node" class:lit={Boolean(snapshot.active_stream)}>
          {isWeb ? "WEB AUDIO" : isMobile ? "NATIVE AUDIO" : "RODIO ENGINE"}
        </span>
      </div>

      {#if snapshot.active_stream}
        <dl class="spec-grid mono">
          <div class="spec-row">
            <dt>VIDEO ID</dt>
            <dd>{snapshot.active_stream.video_id}</dd>
          </div>
          <div class="spec-row">
            <dt>UPSTREAM HOST</dt>
            <dd>{snapshot.active_stream.source_host}</dd>
          </div>
          <div class="spec-row">
            <dt>LOCAL PROXY</dt>
            <dd>{snapshot.active_stream.proxy_url}</dd>
          </div>
          <div class="spec-row">
            <dt>CACHE FILE</dt>
            <dd>
              {snapshot.active_stream.cached
                ? snapshot.active_stream.cache_path ?? "Cached"
                : "Streaming in-flight"}
            </dd>
          </div>
        </dl>

        {#if snapshot.active_stream.sponsorblock_segments.length > 0}
          <div class="seg-block">
            <span class="cap-idx mono">SKIPPED SEGMENTS</span>
            <div class="seg-chips mono">
              {#each snapshot.active_stream.sponsorblock_segments as seg, idx (`${seg.category}-${idx}`)}
                <span class="seg-pill">
                  {seg.category} · {formatDuration(seg.start_secs)} - {formatDuration(seg.end_secs)}
                </span>
              {/each}
            </div>
          </div>
        {/if}
      {:else}
        <div class="info-box">
          <span class="info-box-icon" aria-hidden="true">
            <Info size={15} />
          </span>
          <div class="info-box-body">
            <span class="info-box-title">No active stream</span>
            <p class="info-box-copy">
              Start playback on the Deck to inspect live signal routing, proxy URL, and SponsorBlock segments.
            </p>
          </div>
        </div>
      {/if}
    </div>

    <div class="studio-card">
      <div class="card-cap">
        <span class="cap-idx mono">PRIVACY &amp; NIM SESSION LOG</span>
        <span class="policy-pill">
          <ShieldCheck size={12} />
          <span>{snapshot.network_policy}</span>
        </span>
      </div>

      {#if snapshot.ai_logs.length === 0}
        <div class="info-box">
          <span class="info-box-icon" aria-hidden="true">
            <Info size={15} />
          </span>
          <div class="info-box-body">
            <p class="info-box-copy">Zero AI requests sent in this session.</p>
          </div>
        </div>
      {:else}
        <div class="log-table-wrap">
          <table class="log-table mono">
            <thead>
              <tr>
                <th>Feature</th>
                <th>Model</th>
                <th>Status</th>
                <th>Latency</th>
                <th>Tokens</th>
                <th>Prompt</th>
              </tr>
            </thead>
            <tbody>
              {#each snapshot.ai_logs.slice().reverse() as entry (entry.id)}
                <tr>
                  <td>{entry.feature}</td>
                  <td>{entry.model}</td>
                  <td>{entry.status}</td>
                  <td>{entry.latency_ms} ms</td>
                  <td>{entry.tokens_used ?? "-"}</td>
                  <td class="preview">{entry.prompt_preview}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </div>
  {:else if error}
    <div class="info-box err" role="alert">
      <span class="info-box-icon" aria-hidden="true">
        <AlertTriangle size={15} />
      </span>
      <div class="info-box-body">
        <span class="info-box-title">Failed to load signal telemetry</span>
        <p class="info-box-copy mono">{error}</p>
      </div>
      <button type="button" class="pill-btn" onclick={onRefresh}>
        <RefreshCw size={13} />
        <span>Retry</span>
      </button>
    </div>
  {:else}
    <div class="info-box info">
      <span class="info-box-icon" aria-hidden="true">
        <Info size={15} />
      </span>
      <div class="info-box-body">
        <span class="info-box-title">Loading signal telemetry...</span>
        <p class="info-box-copy">
          Fetching local cache metrics, proxy state, and session privacy logs. Click Refresh if this persists.
        </p>
      </div>
    </div>
  {/if}
</section>

<ConfirmDangerDialog
  open={confirmCacheClear}
  title="Purge local audio cache?"
  description="All cached audio tracks on disk will be deleted. Playlists, liked songs, and settings stay intact."
  items={snapshot ? [`${snapshot.cached_tracks} cached audio files (${formatBytes(snapshot.cache_bytes)})`] : []}
  confirmLabel="Purge Cache"
  busy={clearing}
  onConfirm={runClearCache}
  onCancel={() => (confirmCacheClear = false)}
/>

<style>
  .studio-inspector {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .stage-banner {
    position: relative;
    overflow: hidden;
    padding: 20px 22px;
    border-radius: 14px;
    background: linear-gradient(135deg, var(--deck-surface) 0%, var(--deck-bg) 100%);
    border: 1px solid var(--deck-border-strong);
  }

  .banner-wedge {
    position: absolute;
    top: 0;
    right: -24px;
    width: 190px;
    height: 100%;
    background: linear-gradient(155deg, rgba(235, 50, 35, 0.13), transparent 70%);
    clip-path: polygon(36% 0, 100% 0, 100% 100%, 0 100%);
    pointer-events: none;
  }

  .banner-wm {
    position: absolute;
    right: 14px;
    bottom: -6px;
    font-family: var(--font-display);
    font-weight: 800;
    font-size: 68px;
    line-height: 0.85;
    letter-spacing: -0.02em;
    color: rgba(255, 255, 255, 0.03);
    pointer-events: none;
    user-select: none;
  }

  .banner-row {
    position: relative;
    z-index: 2;
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
  }

  .banner-titles {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .signal-pill {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    width: fit-content;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.1em;
    padding: 4px 10px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.05);
    border: 1px solid var(--deck-border);
    color: var(--deck-muted);
  }

  .signal-pill .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--deck-muted);
  }

  .signal-pill.live {
    color: #22c55e;
    border-color: rgba(34, 197, 94, 0.36);
    background: rgba(34, 197, 94, 0.1);
  }

  .signal-pill.live .dot {
    background: #22c55e;
    box-shadow: 0 0 8px #22c55e;
  }

  h2 {
    margin: 0;
    font-family: var(--font-display);
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.015em;
  }

  .banner-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .pill-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 500;
    padding: 7px 13px;
    border-radius: 999px;
    border: 1px solid var(--deck-border-strong);
    background: rgba(255, 255, 255, 0.04);
    color: var(--deck-text);
    transition: border-color 140ms ease, background-color 140ms ease;
  }

  .pill-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
    border-color: rgba(255, 255, 255, 0.28);
  }

  .pill-btn.danger:hover:not(:disabled) {
    border-color: rgba(235, 50, 35, 0.65);
    color: #ff6255;
    background: rgba(235, 50, 35, 0.12);
  }

  .pill-btn:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .telemetry-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(158px, 1fr));
    gap: 10px;
  }

  .metric-box {
    background: var(--deck-surface);
    border: 1px solid var(--deck-border);
    border-radius: 12px;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .metric-tag {
    font-size: 10px;
    letter-spacing: 0.09em;
    color: var(--deck-muted);
  }

  .metric-val {
    font-size: 20px;
    font-weight: 700;
    color: var(--deck-text);
  }

  .metric-val.accent {
    color: var(--accent);
  }

  .metric-sub {
    font-size: 11px;
    color: var(--deck-muted);
  }

  .cap-bar {
    height: 4px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.07);
    overflow: hidden;
    margin: 2px 0;
  }

  .cap-fill {
    height: 100%;
    background: var(--accent);
    border-radius: 999px;
    transition: width 220ms ease;
  }

  .studio-card {
    background: var(--deck-surface);
    border: 1px solid var(--deck-border);
    border-radius: 12px;
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
    max-width: 100%;
  }

  .card-cap {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px 10px;
    flex-wrap: wrap;
    min-width: 0;
  }

  .cap-idx {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.1em;
    color: var(--accent);
  }

  .cap-badge {
    font-size: 10.5px;
    padding: 3px 9px;
    border-radius: 999px;
    border: 1px solid var(--deck-border-strong);
    color: var(--deck-text);
    background: rgba(255, 255, 255, 0.04);
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pipeline-strip {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    padding: 10px 12px;
    border-radius: 8px;
    background: rgba(0, 0, 0, 0.28);
    border: 1px solid rgba(255, 255, 255, 0.06);
    font-size: 10.5px;
  }

  .pipeline-strip .node {
    padding: 4px 8px;
    border-radius: 5px;
    color: var(--deck-muted);
    background: rgba(255, 255, 255, 0.04);
  }

  .pipeline-strip .node.lit {
    color: #fff;
    background: rgba(235, 50, 35, 0.18);
    border: 1px solid rgba(235, 50, 35, 0.45);
  }

  .pipeline-strip .arrow {
    color: var(--deck-muted);
    opacity: 0.6;
  }

  .spec-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 10px 16px;
    margin: 0;
  }

  .spec-row {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding-bottom: 8px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.05);
  }

  .spec-row dt {
    font-size: 9.5px;
    letter-spacing: 0.09em;
    color: var(--deck-muted);
  }

  .spec-row dd {
    margin: 0;
    font-size: 12px;
    color: var(--deck-text);
    word-break: break-all;
  }

  .seg-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .seg-chips {
    display: flex;
    gap: 7px;
    flex-wrap: wrap;
  }

  .seg-pill {
    font-size: 11px;
    padding: 4px 9px;
    border-radius: 6px;
    background: rgba(34, 197, 94, 0.12);
    border: 1px solid rgba(34, 197, 94, 0.35);
    color: #4ade80;
  }

  .policy-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    color: var(--deck-muted);
  }

  .log-table-wrap {
    overflow-x: auto;
  }

  .log-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 11.5px;
  }

  .log-table th,
  .log-table td {
    text-align: left;
    padding: 7px 8px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.06);
  }

  .log-table th {
    color: var(--deck-muted);
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }

  .preview {
    max-width: 240px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  @media (max-width: 600px) {
    .stage-banner {
      padding: 16px;
    }

    .banner-wm {
      font-size: 46px;
    }

    .telemetry-grid {
      grid-template-columns: repeat(2, 1fr);
    }

    .spec-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
