export interface ReleaseLinks {
  version: string;
  releaseUrl: string;
  windowsUrl: string;
  windowsAssetName: string;
  windowsLive: boolean;
  androidUrl: string;
  androidAssetName: string;
  androidLive: boolean;
}

export const GITHUB_REPO_URL = "https://github.com/GokulAnand14/Tunify";
export const GITHUB_RELEASES_URL = "https://github.com/GokulAnand14/Tunify/releases";
const LATEST_RELEASE_API = "https://api.github.com/repos/GokulAnand14/Tunify/releases/latest";

const KNOWN_V010_RELEASE_URL = "https://github.com/GokulAnand14/Tunify/releases/tag/v0.1.0";
const KNOWN_V010_EXE_URL =
  "https://github.com/GokulAnand14/Tunify/releases/download/v0.1.0/Tunify_0.1.0_x64-setup.exe";

const FALLBACK_LINKS: ReleaseLinks = {
  version: "v0.1.0",
  releaseUrl: KNOWN_V010_RELEASE_URL,
  windowsUrl: KNOWN_V010_EXE_URL,
  windowsAssetName: "Tunify_0.1.0_x64-setup.exe",
  windowsLive: true,
  androidUrl: KNOWN_V010_RELEASE_URL,
  androidAssetName: "app-debug.apk (upload pending)",
  androidLive: false,
};

interface GitHubAsset {
  name?: string;
  browser_download_url?: string;
}

interface GitHubReleasePayload {
  tag_name?: string;
  html_url?: string;
  assets?: GitHubAsset[];
}

export async function fetchLatestReleaseLinks(): Promise<ReleaseLinks> {
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 3500);

  try {
    const resp = await fetch(LATEST_RELEASE_API, {
      headers: { Accept: "application/vnd.github+json" },
      signal: controller.signal,
    });
    if (!resp.ok) return FALLBACK_LINKS;

    const data = (await resp.json()) as GitHubReleasePayload;
    const assets = Array.isArray(data.assets) ? data.assets : [];

    const winAsset = assets.find(
      (a) =>
        typeof a.name === "string" &&
        a.name.toLowerCase().endsWith(".exe") &&
        !a.name.toLowerCase().endsWith(".sig") &&
        typeof a.browser_download_url === "string",
    );

    const apkAsset = assets.find(
      (a) =>
        typeof a.name === "string" &&
        a.name.toLowerCase().endsWith(".apk") &&
        typeof a.browser_download_url === "string",
    );

    const releaseUrl = data.html_url || KNOWN_V010_RELEASE_URL;

    return {
      version: data.tag_name || FALLBACK_LINKS.version,
      releaseUrl,
      windowsUrl: winAsset?.browser_download_url || FALLBACK_LINKS.windowsUrl,
      windowsAssetName: winAsset?.name || FALLBACK_LINKS.windowsAssetName,
      windowsLive: Boolean(winAsset),
      androidUrl: apkAsset?.browser_download_url || releaseUrl,
      androidAssetName: apkAsset?.name || "app-debug.apk (upload pending)",
      androidLive: Boolean(apkAsset),
    };
  } catch {
    return FALLBACK_LINKS;
  } finally {
    clearTimeout(timeout);
  }
}
