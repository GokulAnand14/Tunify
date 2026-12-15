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

const KNOWN_LATEST_TAG = "v1.0.0-beta";
const KNOWN_LATEST_RELEASE_URL = `https://github.com/GokulAnand14/Tunify/releases/tag/${KNOWN_LATEST_TAG}`;
const KNOWN_LATEST_EXE_NAME = "Tunify_1.0.0-beta_x64-setup.exe";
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
    if (!resp.ok) return DEFAULT_RELEASE_LINKS;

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

    const releaseUrl = data.html_url || KNOWN_LATEST_RELEASE_URL;

    return {
      version: data.tag_name || DEFAULT_RELEASE_LINKS.version,
      releaseUrl,
      windowsUrl: winAsset?.browser_download_url || releaseUrl,
      windowsAssetName: winAsset?.name || "Windows installer (pending)",
      windowsLive: Boolean(winAsset),
      androidUrl: apkAsset?.browser_download_url || releaseUrl,
      androidAssetName: apkAsset?.name || "app-release.apk (upload pending)",
      androidLive: Boolean(apkAsset),
    };
  } catch {
    return DEFAULT_RELEASE_LINKS;
  } finally {
    clearTimeout(timeout);
  }
}
