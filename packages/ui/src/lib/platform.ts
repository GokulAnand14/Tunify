import { getTunifyTransport } from "./bridge";

export function isMobileRuntime(): boolean {
  if (getTunifyTransport().kind === "capacitor") return true;
  return typeof navigator !== "undefined" && /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
}

export function isTouchLayout(): boolean {
  if (isMobileRuntime()) return true;
  if (typeof window === "undefined") return false;
  return window.matchMedia("(hover: none), (max-width: 900px)").matches;
}
