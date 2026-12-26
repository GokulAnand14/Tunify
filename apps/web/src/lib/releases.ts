export interface ReleaseLinks {
  version: string;
  releaseUrl: string;
  windowsUrl: string;
  windowsAssetName: string;
  windowsSha256?: string;
  windowsLive: boolean;
  androidUrl: string;
  androidAssetName: string;
  androidSha256?: string;
  androidLive: boolean;
}

export const GITHUB_REPO_URL = "https://github.com/GokulAnand14/Tunify";
export const GITHUB_RELEASES_URL = "https://github.com/GokulAnand14/Tunify/releases";
const RELEASES_LIST_API = "https://api.github.com/repos/GokulAnand14/Tunify/releases?per_page=10";

const KNOWN_LATEST_TAG = "v1.5.0-beta";
const KNOWN_LATEST_RELEASE_URL = `https://github.com/GokulAnand14/Tunify/releases/tag/${KNOWN_LATEST_TAG}`;
const KNOWN_LATEST_EXE_NAME = "Tunify_1.5.0-beta_x64-setup.exe";
const KNOWN_LATEST_EXE_URL = `https://github.com/GokulAnand14/Tunify/releases/download/${KNOWN_LATEST_TAG}/${KNOWN_LATEST_EXE_NAME}`;
const KNOWN_LATEST_APK_NAME = "app-release.apk";
const KNOWN_LATEST_APK_URL = `https://github.com/GokulAnand14/Tunify/releases/download/${KNOWN_LATEST_TAG}/${KNOWN_LATEST_APK_NAME}`;

export const DEFAULT_RELEASE_LINKS: ReleaseLinks = {
  version: KNOWN_LATEST_TAG,
  releaseUrl: KNOWN_LATEST_RELEASE_URL,
  windowsUrl: KNOWN_LATEST_EXE_URL,
  windowsAssetName: KNOWN_LATEST_EXE_NAME,
  windowsLive: true,
  androidUrl: KNOWN_LATEST_APK_URL,
  androidAssetName: KNOWN_LATEST_APK_NAME,
  androidLive: true,
};

interface GitHubAsset {
  name?: string;
  browser_download_url?: string;
  digest?: string | null;
}

interface GitHubReleasePayload {
  tag_name?: string;
  html_url?: string;
  draft?: boolean;
  prerelease?: boolean;
  assets?: GitHubAsset[];
}

function parseSha256Digest(digest?: string | null): string | undefined {
  if (typeof digest !== "string") return undefined;
  const trimmed = digest.trim();
  if (!trimmed) return undefined;
  const raw = trimmed.toLowerCase().startsWith("sha256:") ? trimmed.slice(7) : trimmed;
  return /^[0-9a-f]{64}$/i.test(raw) ? raw.toLowerCase() : undefined;
}

function pickApkAsset(assets: GitHubAsset[]): GitHubAsset | undefined {
  const apkAssets = assets.filter(
    (a) =>
      typeof a.name === "string" &&
      a.name.toLowerCase().endsWith(".apk") &&
      typeof a.browser_download_url === "string",
  );
  if (apkAssets.length === 0) return undefined;

  return (
    apkAssets.find((a) => a.name!.toLowerCase() === "app-release.apk") ??
    apkAssets.find((a) => a.name!.toLowerCase().includes("release")) ??
    apkAssets.find((a) => a.name!.toLowerCase() === "app-debug.apk") ??
    apkAssets[0]
  );
}

export async function fetchLatestReleaseLinks(): Promise<ReleaseLinks> {
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 3500);

  try {
    const resp = await fetch(RELEASES_LIST_API, {
      headers: { Accept: "application/vnd.github+json" },
      signal: controller.signal,
    });
    if (!resp.ok) return DEFAULT_RELEASE_LINKS;

    const list = (await resp.json()) as GitHubReleasePayload[];
    const published = Array.isArray(list) ? list.filter((r) => !r.draft) : [];
    const data = published.find((r) => !r.prerelease) ?? published[0];
    if (!data) return DEFAULT_RELEASE_LINKS;
    const assets = Array.isArray(data.assets) ? data.assets : [];

    const winAsset = assets.find(
      (a) =>
        typeof a.name === "string" &&
        a.name.toLowerCase().endsWith(".exe") &&
        !a.name.toLowerCase().endsWith(".sig") &&
        typeof a.browser_download_url === "string",
    );

    const apkAsset = pickApkAsset(assets);
    const releaseUrl = data.html_url || KNOWN_LATEST_RELEASE_URL;

    return {
      version: data.tag_name || DEFAULT_RELEASE_LINKS.version,
      releaseUrl,
      windowsUrl: winAsset?.browser_download_url || releaseUrl,
      windowsAssetName: winAsset?.name || "Windows installer (pending)",
      windowsSha256: parseSha256Digest(winAsset?.digest),
      windowsLive: Boolean(winAsset),
      androidUrl: apkAsset?.browser_download_url || releaseUrl,
      androidAssetName: apkAsset?.name || "app-release.apk (upload pending)",
      androidSha256: parseSha256Digest(apkAsset?.digest),
      androidLive: Boolean(apkAsset),
    };
  } catch {
    return DEFAULT_RELEASE_LINKS;
  } finally {
    clearTimeout(timeout);
  }
}
