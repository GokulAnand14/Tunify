<script lang="ts">
  import type { EqSettings } from "@tunify/shared-types";

  const BAND_LABELS = ["60", "170", "310", "600", "1k", "3k", "6k", "12k", "14k", "16k"];

  const EQ_PRESETS: { name: string; bands: number[] }[] = [
    { name: "Flat", bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
    { name: "Bass Booster", bands: [8.8, 7.2, 5.6, 3.2, 0.8, 0, 0, 0, 0, 0] },
    { name: "Club", bands: [0, 0, 8.0, 5.6, 5.6, 5.6, 3.2, 0, 0, 0] },
    { name: "Dance", bands: [9.6, 7.2, 2.4, 0, 0, -5.6, -7.2, -7.2, 0, 0] },
    { name: "Full Bass & Treble", bands: [7.2, 5.6, 0, -7.2, -4.8, 1.6, 8.0, 11.2, 12.0, 12.0] },
    { name: "Headphones", bands: [4.8, 11.2, 5.6, -3.2, -2.4, 1.6, 4.8, 9.6, 12.0, 12.0] },
    { name: "Pop", bands: [-1.6, 4.8, 7.2, 8.0, 5.6, 0, -2.4, -2.4, -1.6, -1.6] },
    { name: "Rock", bands: [8.0, 4.8, -5.6, -8.0, -3.2, 4.0, 8.8, 11.2, 11.2, 11.2] },
    { name: "Soft", bands: [4.8, 1.6, 0, -2.4, 0, 4.0, 8.0, 9.6, 11.2, 12.0] },
    { name: "Techno", bands: [8.0, 5.6, 0, -5.6, -4.8, 0, 8.0, 9.6, 9.6, 8.8] },
    { name: "Vocal Booster", bands: [-2.4, -4.8, -4.8, 1.6, 5.6, 5.6, 4.0, 1.6, 0, -2.4] },
    { name: "Night Listening", bands: [-4.8, -3.2, -1.6, 0.8, 2.4, 3.2, 2.4, 0.8, -1.6, -3.2] },
  ];

  interface Props {
    value: EqSettings;
    onChange: (next: EqSettings) => void;
  }

  let { value, onChange }: Props = $props();

  function cloneEq(patch?: Partial<EqSettings>): EqSettings {
    return {
      enabled: value.enabled,
      preamp_db: value.preamp_db,
      bands_db: [...(value.bands_db ?? [0, 0, 0, 0, 0, 0, 0, 0, 0, 0])],
      balance: value.balance,
      mono: value.mono,
      preset: value.preset,
      ...patch,
    };
  }

  function selectPreset(name: string) {
    const found = EQ_PRESETS.find((p) => p.name === name);
    if (!found) return;
    onChange(
      cloneEq({
        enabled: name === "Flat" ? value.enabled : true,
        bands_db: [...found.bands],
        preset: name,
      }),
    );
  }

  function updateBand(idx: number, raw: number) {
    const nextBands = [...(value.bands_db ?? [0, 0, 0, 0, 0, 0, 0, 0, 0, 0])];
    nextBands[idx] = Math.max(-12, Math.min(12, Math.round(raw * 10) / 10));
    onChange(cloneEq({ enabled: true, bands_db: nextBands, preset: "Custom" }));
  }

  function fmtDb(v: number): string {
    const rounded = Math.round(v * 10) / 10;
    return `${rounded > 0 ? "+" : ""}${rounded.toFixed(1)}`;
  }
</script>

<div class="eq-shell">
  <div class="eq-top">
    <label class="eq-toggle">
      <input
        type="checkbox"
        class="studio-switch"
        checked={value.enabled}
        onchange={(e) =>
          onChange(cloneEq({ enabled: (e.currentTarget as HTMLInputElement).checked }))}
      />
      <span>10-Band Equalizer &amp; Look-Ahead Limiter</span>
    </label>

    <div class="eq-controls-right">
      <select
        class="eq-select mono"
        aria-label="Equalizer preset"
        value={value.preset ?? "Flat"}
        onchange={(e) => selectPreset((e.currentTarget as HTMLSelectElement).value)}
      >
        {#each EQ_PRESETS as p (p.name)}
          <option value={p.name}>{p.name}</option>
        {/each}
        {#if value.preset === "Custom"}
          <option value="Custom">Custom</option>
        {/if}
      </select>
      <button
        type="button"
        class="eq-reset mono"
        onclick={() =>
          onChange({
            enabled: false,
            preamp_db: 0,
            bands_db: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            balance: 0,
            mono: false,
            preset: "Flat",
          })}
      >
        Reset
      </button>
    </div>
  </div>

  <div class="eq-sliders" class:muted={!value.enabled}>
    <div class="eq-col preamp">
      <span class="eq-val mono">{fmtDb(value.preamp_db)}</span>
      <input
        type="range"
        min="-12"
        max="12"
        step="0.5"
        value={value.preamp_db}
        aria-label="Preamp dB"
        oninput={(e) =>
          onChange(
            cloneEq({
              enabled: true,
              preamp_db: Number((e.currentTarget as HTMLInputElement).value),
            }),
          )}
      />
      <span class="eq-hz mono">PRE</span>
    </div>

    <div class="eq-sep" aria-hidden="true"></div>

    {#each BAND_LABELS as label, idx (label)}
      {@const val = value.bands_db?.[idx] ?? 0}
      <div class="eq-col">
        <span class="eq-val mono">{fmtDb(val)}</span>
        <input
          type="range"
          min="-12"
          max="12"
          step="0.5"
          value={val}
          aria-label={`${label} Hz gain`}
          oninput={(e) => updateBand(idx, Number((e.currentTarget as HTMLInputElement).value))}
        />
        <span class="eq-hz mono">{label}</span>
      </div>
    {/each}
  </div>

  <div class="eq-bottom" class:muted={!value.enabled}>
    <label class="eq-balance">
      <span class="mono">BAL {value.balance === 0 ? "C" : value.balance < 0 ? `L${Math.round(-value.balance * 100)}` : `R${Math.round(value.balance * 100)}`}</span>
      <input
        type="range"
        min="-1"
        max="1"
        step="0.05"
        value={value.balance}
        disabled={!value.enabled}
        aria-label="Stereo balance"
        oninput={(e) =>
          onChange(cloneEq({ balance: Number((e.currentTarget as HTMLInputElement).value) }))}
      />
    </label>

    <label class="eq-mono">
      <input
        type="checkbox"
        checked={value.mono}
        disabled={!value.enabled}
        onchange={(e) =>
          onChange(cloneEq({ mono: (e.currentTarget as HTMLInputElement).checked }))}
      />
      <span class="mono">MONO</span>
    </label>
  </div>
</div>

<style>
  .eq-shell {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 14px;
    border-radius: 10px;
    background: var(--deck-bg);
    border: 1px solid var(--deck-border);
  }

  .eq-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .eq-toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }

  .eq-controls-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .eq-select {
    background: var(--deck-surface);
    color: var(--deck-text);
    border: 1px solid var(--deck-border-strong);
    border-radius: 7px;
    padding: 4px 8px;
    font-size: 11.5px;
  }

  .eq-reset {
    padding: 4px 9px;
    border-radius: 7px;
    border: 1px solid var(--deck-border);
    font-size: 11px;
    color: var(--deck-muted);
  }

  .eq-reset:hover {
    color: var(--deck-text);
    border-color: var(--deck-border-strong);
  }

  .eq-sliders {
    display: flex;
    align-items: center;
    gap: 6px;
    overflow-x: auto;
    padding: 4px 2px;
    transition: opacity 160ms ease;
  }

  .eq-sliders.muted,
  .eq-bottom.muted {
    opacity: 0.5;
  }

  .eq-bottom.muted input:disabled {
    cursor: not-allowed;
  }

  .eq-col {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    min-width: 34px;
    flex: 1;
  }

  .eq-col input[type="range"] {
    writing-mode: vertical-lr;
    direction: rtl;
    width: 18px;
    height: 92px;
    accent-color: var(--accent);
    cursor: pointer;
  }

  .eq-sep {
    width: 1px;
    height: 96px;
    background: var(--deck-border);
    margin: 0 2px;
  }

  .eq-val {
    font-size: 9.5px;
    color: var(--deck-muted);
    letter-spacing: -0.02em;
  }

  .eq-hz {
    font-size: 10px;
    font-weight: 600;
    color: var(--deck-text);
  }

  .eq-bottom {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
    padding-top: 4px;
    border-top: 1px solid var(--deck-border);
  }

  .eq-balance {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 11px;
    color: var(--deck-muted);
    flex: 1;
    min-width: 180px;
  }

  .eq-balance input {
    flex: 1;
    accent-color: var(--accent);
  }

  .eq-mono {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    color: var(--deck-muted);
    cursor: pointer;
  }
</style>
