use std::cmp::Ordering;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tunify_core::UpdateChannel;
use url::Url;

const GITHUB_RELEASES_LIST_URL: &str =
    "https://api.github.com/repos/GokulAnand14/Tunify/releases?per_page=100";
const GITHUB_RELEASES_PAGE_URL: &str = "https://github.com/GokulAnand14/Tunify/releases";
const ALLOWED_GITHUB_PATH_PREFIX: &str = "/gokulanand14/tunify/";
const UPDATE_USER_AGENT: &str = "Tunify/1.5";

static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn http_client() -> Result<&'static reqwest::Client, String> {
    if let Some(client) = HTTP_CLIENT.get() {
        return Ok(client);
    }
    let built = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(UPDATE_USER_AGENT)
        .build()
        .map_err(|e| format!("failed to build update HTTP client: {e}"))?;
    let _ = HTTP_CLIENT.set(built);
    HTTP_CLIENT
        .get()
        .ok_or_else(|| "update HTTP client unavailable".to_string())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_name: String,
    pub release_notes: String,
    pub release_url: String,
    pub download_url: String,
    pub asset_name: Option<String>,
    pub manifest_url: Option<String>,
    pub published_at: Option<String>,
    pub platform: String,
    pub is_prerelease: bool,
    pub channel: UpdateChannel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GithubRelease {
    pub tag_name: String,
    pub name: Option<String>,
    pub body: Option<String>,
    pub html_url: String,
    pub published_at: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreId {
    Num(u64),
    Text(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (PreId::Num(a), PreId::Num(b)) => a.cmp(b),
            (PreId::Num(_), PreId::Text(_)) => Ordering::Less,
            (PreId::Text(_), PreId::Num(_)) => Ordering::Greater,
            (PreId::Text(a), PreId::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn normalize_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['v', 'V'])
        .split('+')
        .next()
        .unwrap_or("")
        .to_string()
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let cleaned = normalize_version(raw);
    if cleaned.is_empty() {
        return None;
    }

    let (core, pre_raw) = match cleaned.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (cleaned.as_str(), None),
    };

    let mut nums = core.split('.');
    let major = nums.next()?.parse::<u64>().ok()?;
    let minor = nums.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = nums.next().unwrap_or("0").parse::<u64>().ok()?;
    if nums.next().is_some() {
        return None;
    }

    let pre = match pre_raw {
        Some(p) if !p.is_empty() => p
            .split('.')
            .map(|part| match part.parse::<u64>() {
                Ok(n) => PreId::Num(n),
                Err(_) => PreId::Text(part.to_ascii_lowercase()),
            })
            .collect(),
        _ => Vec::new(),
    };

    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn is_allowed_release_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    match host.to_ascii_lowercase().as_str() {
        "github.com" => parsed
            .path()
            .to_ascii_lowercase()
            .starts_with(ALLOWED_GITHUB_PATH_PREFIX),
        "release-assets.githubusercontent.com" | "objects.githubusercontent.com" => true,
        _ => false,
    }
}

pub fn parse_sha256_digest(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let (prefix, hex) = raw.split_once(':')?;
    if !prefix.eq_ignore_ascii_case("sha256") {
        return None;
    }
    let hex = hex.trim();
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(hex.to_ascii_lowercase())
}

fn safe_release_url(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if is_allowed_release_url(trimmed) {
        trimmed.to_string()
    } else {
        fallback.to_string()
    }
}

pub fn select_asset<'a>(
    assets: &'a [ReleaseAsset],
    target_os: &str,
    target_arch: &str,
) -> Option<&'a ReleaseAsset> {
    let valid: Vec<&ReleaseAsset> = assets
        .iter()
        .filter(|a| {
            is_allowed_release_url(&a.browser_download_url)
                && !a.name.ends_with(".sig")
                && !a.name.ends_with(".idsig")
        })
        .collect();

    let pick = |predicate: &dyn Fn(&str) -> bool| -> Option<&'a ReleaseAsset> {
        valid
            .iter()
            .copied()
            .find(|a| predicate(&a.name.to_ascii_lowercase()))
    };

    match target_os {
        "android" => {
            let arch_hint = match target_arch {
                "aarch64" => "arm64",
                "arm" => "armeabi",
                other => other,
            };
            pick(&|n| n.ends_with(".apk") && n.contains("universal"))
                .or_else(|| pick(&|n| n.ends_with(".apk") && n.contains(arch_hint)))
                .or_else(|| pick(&|n| n.ends_with(".apk")))
        }
        "windows" => {
            let arch_hint = if target_arch == "aarch64" {
                "arm64"
            } else {
                "x64"
            };
            pick(&|n| n.ends_with(".exe") && n.contains(arch_hint))
                .or_else(|| pick(&|n| n.ends_with(".exe")))
                .or_else(|| pick(&|n| n.ends_with(".msi")))
        }
        "macos" => {
            let arch_hint = if target_arch == "aarch64" {
                "aarch64"
            } else {
                "x64"
            };
            pick(&|n| n.ends_with(".dmg") && (n.contains(arch_hint) || n.contains("universal")))
                .or_else(|| pick(&|n| n.ends_with(".dmg")))
                .or_else(|| pick(&|n| n.ends_with(".app.tar.gz")))
        }
        "linux" => {
            let (wanted, forbidden): (&[&str], &[&str]) = match target_arch {
                "aarch64" | "arm64" => (&["aarch64", "arm64"], &["x86_64", "amd64", "x64"]),
                "x86_64" | "amd64" | "x64" => (&["x86_64", "amd64", "x64"], &["aarch64", "arm64"]),
                other => {
                    let exact = |ext: &str| {
                        pick(&|n| n.ends_with(ext) && n.contains(other))
                            .or_else(|| pick(&|n| n.ends_with(ext)))
                    };
                    return exact(".appimage")
                        .or_else(|| exact(".deb"))
                        .or_else(|| exact(".rpm"));
                }
            };
            let matches_arch = |n: &str| wanted.iter().any(|h| n.contains(h));
            let is_compatible = |n: &str| !forbidden.iter().any(|h| n.contains(h));
            let pick_ext = |ext: &str| {
                pick(&|n| n.ends_with(ext) && matches_arch(n))
                    .or_else(|| pick(&|n| n.ends_with(ext) && is_compatible(n)))
            };
            pick_ext(".appimage")
                .or_else(|| pick_ext(".deb"))
                .or_else(|| pick_ext(".rpm"))
        }
        _ => None,
    }
}

pub fn select_manifest_url(assets: &[ReleaseAsset]) -> Option<String> {
    assets
        .iter()
        .find(|a| {
            a.name.eq_ignore_ascii_case("latest.json")
                && is_allowed_release_url(&a.browser_download_url)
        })
        .map(|a| a.browser_download_url.trim().to_string())
}

pub fn pick_best_release(
    releases: Vec<GithubRelease>,
    channel: UpdateChannel,
) -> Option<GithubRelease> {
    let non_draft: Vec<GithubRelease> = releases.into_iter().filter(|r| !r.draft).collect();
    if non_draft.is_empty() {
        return None;
    }

    let pool: Vec<GithubRelease> = match channel {
        UpdateChannel::Stable => non_draft.into_iter().filter(|r| !r.prerelease).collect(),
        UpdateChannel::Beta => non_draft,
    };

    if pool.is_empty() {
        return None;
    }

    pool.into_iter().max_by(
        |a, b| match (parse_semver(&a.tag_name), parse_semver(&b.tag_name)) {
            (Some(va), Some(vb)) => va.cmp(&vb),
            (Some(_), None) => Ordering::Greater,
            (None, Some(_)) => Ordering::Less,
            (None, None) => a.published_at.cmp(&b.published_at),
        },
    )
}

pub fn build_update_info(
    current_version: &str,
    release: GithubRelease,
    target_os: &str,
    target_arch: &str,
    channel: UpdateChannel,
) -> UpdateInfo {
    let latest_version = normalize_version(&release.tag_name);
    let update_available = !release.draft && is_newer_version(current_version, &latest_version);
    let release_url = safe_release_url(&release.html_url, GITHUB_RELEASES_PAGE_URL);
    let asset = select_asset(&release.assets, target_os, target_arch);
    let manifest_url = select_manifest_url(&release.assets);
    let download_url = asset
        .map(|a| safe_release_url(&a.browser_download_url, &release_url))
        .unwrap_or_else(|| release_url.clone());
    let sha256 = asset.and_then(|a| parse_sha256_digest(a.digest.as_deref()));

    let release_name = release
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("v{latest_version}"));

    UpdateInfo {
        current_version: normalize_version(current_version),
        latest_version,
        update_available,
        release_name,
        release_notes: release.body.unwrap_or_default().trim().to_string(),
        release_url,
        download_url,
        asset_name: asset.map(|a| a.name.clone()),
        manifest_url,
        published_at: release.published_at,
        platform: target_os.to_string(),
        is_prerelease: release.prerelease || release.tag_name.contains('-'),
        channel,
        sha256,
    }
}

fn up_to_date_info(current_version: &str, channel: UpdateChannel) -> UpdateInfo {
    let clean = normalize_version(current_version);
    UpdateInfo {
        current_version: clean.clone(),
        latest_version: clean.clone(),
        update_available: false,
        release_name: format!("v{clean}"),
        release_notes: String::new(),
        release_url: GITHUB_RELEASES_PAGE_URL.to_string(),
        download_url: GITHUB_RELEASES_PAGE_URL.to_string(),
        asset_name: None,
        manifest_url: None,
        published_at: None,
        platform: std::env::consts::OS.to_string(),
        is_prerelease: clean.contains('-'),
        channel,
        sha256: None,
    }
}

pub async fn check_github_release(current_version: &str) -> Result<UpdateInfo, String> {
    check_github_release_with_channel(current_version, UpdateChannel::default()).await
}

pub async fn check_github_release_with_channel(
    current_version: &str,
    channel: UpdateChannel,
) -> Result<UpdateInfo, String> {
    let client = http_client()?;

    let resp = client
        .get(GITHUB_RELEASES_LIST_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub releases: {e}"))?;

    if resp.status() == StatusCode::NOT_FOUND {
        return Ok(up_to_date_info(current_version, channel));
    }

    if !resp.status().is_success() {
        return Err(format!("GitHub releases returned HTTP {}", resp.status()));
    }

    let releases: Vec<GithubRelease> = resp
        .json()
        .await
        .map_err(|e| format!("invalid GitHub releases payload: {e}"))?;

    let Some(release) = pick_best_release(releases, channel) else {
        return Ok(up_to_date_info(current_version, channel));
    };

    Ok(build_update_info(
        current_version,
        release,
        std::env::consts::OS,
        std::env::consts::ARCH,
        channel,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prereleases() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "V0.2.0"));
        assert!(is_newer_version("1.0.0-beta", "1.5.0-beta"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer_version("0.2.0-alpha.1", "0.2.0-beta.1"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.2.0", "0.2.0-rc.1"));
    }

    #[test]
    fn channel_selection_respects_stable_and_beta() {
        let stable = GithubRelease {
            tag_name: "v1.4.0".into(),
            name: None,
            body: None,
            html_url: "https://github.com/GokulAnand14/Tunify/releases/tag/v1.4.0".into(),
            published_at: Some("2026-12-10T00:00:00Z".into()),
            draft: false,
            prerelease: false,
            assets: Vec::new(),
        };
        let beta = GithubRelease {
            tag_name: "v1.5.0-beta".into(),
            name: None,
            body: None,
            html_url: "https://github.com/GokulAnand14/Tunify/releases/tag/v1.5.0-beta".into(),
            published_at: Some("2026-12-17T00:00:00Z".into()),
            draft: false,
            prerelease: true,
            assets: Vec::new(),
        };

        let picked_stable =
            pick_best_release(vec![stable.clone(), beta.clone()], UpdateChannel::Stable).unwrap();
        assert_eq!(picked_stable.tag_name, "v1.4.0");

        let picked_beta = pick_best_release(vec![stable, beta], UpdateChannel::Beta).unwrap();
        assert_eq!(picked_beta.tag_name, "v1.5.0-beta");
    }

    #[test]
    fn select_asset_picks_expected_binary_per_platform() {
        let assets = vec![
            ReleaseAsset {
                name: "Tunify_0.2.0_x64-setup.exe".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_x64-setup.exe".into(),
                digest: None,
            },
            ReleaseAsset {
                name: "Tunify_0.2.0_x64-setup.exe.sig".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_x64-setup.exe.sig".into(),
                digest: None,
            },
            ReleaseAsset {
                name: "Tunify_0.2.0_amd64.AppImage".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_amd64.AppImage".into(),
                digest: None,
            },
            ReleaseAsset {
                name: "Tunify_0.2.0_aarch64.dmg".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_aarch64.dmg".into(),
                digest: None,
            },
            ReleaseAsset {
                name: "app-universal-release.apk".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/app-universal-release.apk".into(),
                digest: None,
            },
            ReleaseAsset {
                name: "latest.json".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/latest.json".into(),
                digest: None,
            },
        ];

        assert_eq!(
            select_asset(&assets, "windows", "x86_64").map(|a| a.name.as_str()),
            Some("Tunify_0.2.0_x64-setup.exe")
        );
        assert_eq!(
            select_asset(&assets, "linux", "x86_64").map(|a| a.name.as_str()),
            Some("Tunify_0.2.0_amd64.AppImage")
        );
        assert_eq!(
            select_asset(&assets, "macos", "aarch64").map(|a| a.name.as_str()),
            Some("Tunify_0.2.0_aarch64.dmg")
        );
        assert_eq!(
            select_asset(&assets, "android", "aarch64").map(|a| a.name.as_str()),
            Some("app-universal-release.apk")
        );
        assert_eq!(
            select_manifest_url(&assets).as_deref(),
            Some("https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/latest.json")
        );
    }

    #[test]
    fn builds_update_info_and_falls_back_to_release_page() {
        let release = GithubRelease {
            tag_name: "v0.2.0".into(),
            name: Some("Tunify 0.2.0".into()),
            body: Some("- Added update checker".into()),
            html_url: "https://github.com/GokulAnand14/Tunify/releases/tag/v0.2.0".into(),
            published_at: Some("2026-12-03T12:00:00Z".into()),
            draft: false,
            prerelease: false,
            assets: Vec::new(),
        };

        let info = build_update_info("0.1.0", release, "android", "aarch64", UpdateChannel::Beta);
        assert!(info.update_available);
        assert_eq!(info.latest_version, "0.2.0");
        assert_eq!(info.download_url, info.release_url);
        assert!(info.asset_name.is_none());
        assert!(info.manifest_url.is_none());
        assert!(info.sha256.is_none());
    }

    #[test]
    fn repo_locked_url_validation_rejects_untrusted_urls() {
        assert!(is_allowed_release_url(
            "https://github.com/GokulAnand14/Tunify/releases/tag/v1.5.0"
        ));
        assert!(is_allowed_release_url(
            "https://github.com/gokulanand14/tunify/releases/download/v1.5.0/app.apk"
        ));
        assert!(is_allowed_release_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(is_allowed_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/456"
        ));

        // Rejected: http, attacker repos, prefix confusion, subdomains, userinfo, custom ports
        assert!(!is_allowed_release_url(
            "http://github.com/GokulAnand14/Tunify/releases/tag/v1.5.0"
        ));
        assert!(!is_allowed_release_url(
            "https://github.com/attacker/Tunify/releases/download/v1.5.0/evil.exe"
        ));
        assert!(!is_allowed_release_url(
            "https://github.com/GokulAnand14/Tunify-evil/releases/download/v1.5.0/evil.exe"
        ));
        assert!(!is_allowed_release_url(
            "https://sub.objects.githubusercontent.com/asset"
        ));
        assert!(!is_allowed_release_url(
            "https://github.com.evil.com/GokulAnand14/Tunify/releases"
        ));
        assert!(!is_allowed_release_url(
            "https://user:pass@github.com/GokulAnand14/Tunify/releases"
        ));
        assert!(!is_allowed_release_url(
            "https://github.com:8443/GokulAnand14/Tunify/releases"
        ));
    }

    #[test]
    fn parses_sha256_digest_strictly() {
        let upper = "SHA256:0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF";
        assert_eq!(
            parse_sha256_digest(Some(upper)).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(parse_sha256_digest(Some("sha512:abc")).is_none());
        assert!(parse_sha256_digest(Some("sha256:short")).is_none());
        assert!(
            parse_sha256_digest(Some(
                "sha256:zzzz456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            ))
            .is_none()
        );
        assert!(parse_sha256_digest(None).is_none());

        let release = GithubRelease {
            tag_name: "v2.0.0".into(),
            name: None,
            body: None,
            html_url: "https://evil.example/fake".into(),
            published_at: None,
            draft: false,
            prerelease: false,
            assets: vec![
                ReleaseAsset {
                    name: "Tunify_2.0.0_x64-setup.exe".into(),
                    browser_download_url:
                        "https://github.com/attacker/Tunify/releases/download/v2.0.0/evil.exe"
                            .into(),
                    digest: Some(upper.into()),
                },
                ReleaseAsset {
                    name: "Tunify_2.0.0_x64-setup.exe".into(),
                    browser_download_url:
                        "https://release-assets.githubusercontent.com/ok/setup.exe".into(),
                    digest: Some(upper.into()),
                },
            ],
        };
        let info = build_update_info("1.5.0", release, "windows", "x86_64", UpdateChannel::Stable);
        assert_eq!(info.release_url, GITHUB_RELEASES_PAGE_URL);
        assert_eq!(
            info.download_url,
            "https://release-assets.githubusercontent.com/ok/setup.exe"
        );
        assert_eq!(
            info.sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    fn stable_channel_never_falls_back_to_prerelease() {
        let beta = GithubRelease {
            tag_name: "v1.5.0-beta.2".into(),
            name: None,
            body: None,
            html_url: "https://github.com/GokulAnand14/Tunify/releases/tag/v1.5.0-beta.2".into(),
            published_at: Some("2026-12-17T00:00:00Z".into()),
            draft: false,
            prerelease: true,
            assets: Vec::new(),
        };
        assert!(pick_best_release(vec![beta.clone()], UpdateChannel::Stable).is_none());
        assert_eq!(
            pick_best_release(vec![beta], UpdateChannel::Beta)
                .map(|r| r.tag_name)
                .as_deref(),
            Some("v1.5.0-beta.2")
        );
    }

    #[test]
    fn linux_asset_selection_filters_by_arch() {
        let assets = vec![
            ReleaseAsset {
                name: "Tunify_1.5.0_amd64.AppImage".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v1.5.0/Tunify_1.5.0_amd64.AppImage".into(),
                digest: None,
            },
            ReleaseAsset {
                name: "Tunify_1.5.0_arm64.deb".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v1.5.0/Tunify_1.5.0_arm64.deb".into(),
                digest: None,
            },
        ];
        assert_eq!(
            select_asset(&assets, "linux", "x86_64").map(|a| a.name.as_str()),
            Some("Tunify_1.5.0_amd64.AppImage")
        );
        assert_eq!(
            select_asset(&assets, "linux", "aarch64").map(|a| a.name.as_str()),
            Some("Tunify_1.5.0_arm64.deb")
        );

        let amd64_only = vec![assets[0].clone()];
        assert!(select_asset(&amd64_only, "linux", "aarch64").is_none());
    }
}
