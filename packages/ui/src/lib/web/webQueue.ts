import type { RepeatMode, Track } from "@tunify/shared-types";

export class WebQueueManager {
  private _tracks: Track[] = [];
  private _playOrder: number[] = [];
  private _orderPos: number | undefined = undefined;
  private _repeat: RepeatMode = "off";
  private _shuffle = false;

  tracks(): Track[] {
    return [...this._tracks];
  }

  repeat(): RepeatMode {
    return this._repeat;
  }

  shuffle(): boolean {
    return this._shuffle;
  }

  currentIndex(): number | undefined {
    if (this._orderPos === undefined) return undefined;
    return this._playOrder[this._orderPos];
  }

  currentTrack(): Track | undefined {
    const idx = this.currentIndex();
    return idx !== undefined ? this._tracks[idx] : undefined;
  }

  setQueue(tracks: Track[], startIndex: number): Track | undefined {
    const targetId = tracks[startIndex]?.id;
    const seen = new Set<string>();
    const deduped: Track[] = [];
    for (const track of tracks) {
      if (!seen.has(track.id)) {
        seen.add(track.id);
        deduped.push(track);
      }
    }
    this._tracks = deduped;
    if (this._tracks.length === 0) {
      this._playOrder = [];
      this._orderPos = undefined;
      return undefined;
    }
    const found = targetId ? this._tracks.findIndex((t) => t.id === targetId) : -1;
    const clamped =
      found >= 0 ? found : Math.min(Math.max(0, startIndex), this._tracks.length - 1);
    this.rebuildOrder(clamped);
    this._orderPos = this._shuffle ? 0 : clamped;
    return this.currentTrack();
  }

  enqueue(track: Track): void {
    if (this._tracks.some((t) => t.id === track.id)) return;
    const newIdx = this._tracks.length;
    this._tracks.push(track);
    this._playOrder.push(newIdx);
    if (this._orderPos === undefined) {
      this._orderPos = 0;
    }
  }

  enqueueNext(track: Track): void {
    if (this._tracks.length === 0 || this._orderPos === undefined) {
      this.enqueue(track);
      return;
    }
    const existingIdx = this._tracks.findIndex((t) => t.id === track.id);
    if (existingIdx >= 0) {
      if (existingIdx === this.currentIndex()) return;
      const oldOrderPos = this._playOrder.indexOf(existingIdx);
      if (oldOrderPos >= 0) {
        const curOrderPos = this._orderPos;
        this._playOrder.splice(oldOrderPos, 1);
        const adjustedCur = oldOrderPos < curOrderPos ? curOrderPos - 1 : curOrderPos;
        this._orderPos = adjustedCur;
        const insertPos = Math.min(adjustedCur + 1, this._playOrder.length);
        this._playOrder.splice(insertPos, 0, existingIdx);
      }
      return;
    }
    const newIdx = this._tracks.length;
    this._tracks.push(track);
    const insertPos = Math.min(this._orderPos + 1, this._playOrder.length);
    this._playOrder.splice(insertPos, 0, newIdx);
  }

  removeAt(queueIndex: number): boolean {
    if (queueIndex < 0 || queueIndex >= this._tracks.length) return false;
    const currentIdx = this.currentIndex();
    this._tracks.splice(queueIndex, 1);

    const newOrder: number[] = [];
    for (const idx of this._playOrder) {
      if (idx === queueIndex) continue;
      newOrder.push(idx > queueIndex ? idx - 1 : idx);
    }
    this._playOrder = newOrder;

    if (this._tracks.length === 0) {
      this._orderPos = undefined;
      return true;
    }

    if (currentIdx === queueIndex) {
      const prevPos = this._orderPos ?? 0;
      this._orderPos = Math.min(prevPos, this._playOrder.length - 1);
    } else if (currentIdx !== undefined) {
      const adjusted = currentIdx > queueIndex ? currentIdx - 1 : currentIdx;
      const pos = this._playOrder.indexOf(adjusted);
      this._orderPos = pos >= 0 ? pos : undefined;
    } else {
      this._orderPos = undefined;
    }
    return true;
  }

  moveTrack(from: number, to: number): boolean {
    const len = this._tracks.length;
    if (from < 0 || to < 0 || from >= len || to >= len || from === to) return false;
    const [item] = this._tracks.splice(from, 1);
    this._tracks.splice(to, 0, item);

    this._playOrder = this._playOrder.map((idx) => {
      if (idx === from) return to;
      if (from < to && idx > from && idx <= to) return idx - 1;
      if (from > to && idx >= to && idx < from) return idx + 1;
      return idx;
    });
    return true;
  }

  restore(
    tracks: Track[],
    currentIndex: number | undefined,
    shuffle: boolean,
    repeat: RepeatMode,
  ): void {
    const seen = new Set<string>();
    const deduped: Track[] = [];
    for (const track of tracks) {
      if (!seen.has(track.id)) {
        seen.add(track.id);
        deduped.push(track);
      }
    }
    this._tracks = deduped;
    this._shuffle = shuffle;
    this._repeat = repeat;

    if (this._tracks.length === 0) {
      this._playOrder = [];
      this._orderPos = undefined;
      return;
    }

    const validAnchor =
      currentIndex !== undefined && currentIndex >= 0 && currentIndex < this._tracks.length
        ? currentIndex
        : undefined;
    this.rebuildOrder(validAnchor);
    if (validAnchor === undefined) {
      this._orderPos = undefined;
    } else if (this._shuffle) {
      this._orderPos = 0;
    } else {
      this._orderPos = validAnchor;
    }
  }

  clear(): void {
    this._tracks = [];
    this._playOrder = [];
    this._orderPos = undefined;
  }

  toggleShuffle(): boolean {
    const curIdx = this.currentIndex();
    this._shuffle = !this._shuffle;
    this.rebuildOrder(curIdx);
    if (curIdx !== undefined) {
      const pos = this._playOrder.indexOf(curIdx);
      this._orderPos = pos >= 0 ? pos : 0;
    } else {
      this._orderPos = undefined;
    }
    return this._shuffle;
  }

  cycleRepeat(): RepeatMode {
    if (this._repeat === "off") this._repeat = "all";
    else if (this._repeat === "all") this._repeat = "one";
    else this._repeat = "off";
    return this._repeat;
  }

  next(manualSkip: boolean): Track | undefined {
    if (this._tracks.length === 0) return undefined;
    if (!manualSkip && this._repeat === "one") {
      return this.currentTrack();
    }
    if (this._orderPos === undefined) {
      this._orderPos = 0;
      return this.currentTrack();
    }
    if (this._orderPos + 1 < this._playOrder.length) {
      this._orderPos += 1;
      return this.currentTrack();
    }
    if (this._repeat === "all") {
      if (this._shuffle) {
        this.rebuildOrder(undefined);
      }
      this._orderPos = 0;
      return this.currentTrack();
    }
    return undefined;
  }

  previous(): Track | undefined {
    if (this._tracks.length === 0) return undefined;
    if (this._orderPos === undefined) {
      this._orderPos = 0;
      return this.currentTrack();
    }
    if (this._orderPos > 0) {
      this._orderPos -= 1;
      return this.currentTrack();
    }
    if (this._repeat === "all") {
      this._orderPos = this._playOrder.length - 1;
      return this.currentTrack();
    }
    return this.currentTrack();
  }

  private rebuildOrder(anchorTrackIdx?: number): void {
    const indices = Array.from({ length: this._tracks.length }, (_, i) => i);
    if (this._shuffle) {
      for (let i = indices.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [indices[i], indices[j]] = [indices[j], indices[i]];
      }
      if (anchorTrackIdx !== undefined) {
        const pos = indices.indexOf(anchorTrackIdx);
        if (pos > 0) {
          indices.splice(pos, 1);
          indices.unshift(anchorTrackIdx);
        }
      }
    }
    this._playOrder = indices;
  }
}
