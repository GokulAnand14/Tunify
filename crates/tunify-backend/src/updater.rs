use std::cmp::Ordering;
use std::time::Duration;

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/GokulAnand14/Tunify/releases/latest";
const GITHUB_RELEASES_PAGE_URL: &str = "https://github.com/GokulAnand14/Tunify/releases";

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
    pub published_at: Option<String>,
    pub platform: String,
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
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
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

fn safe_https_url(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") {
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
            a.browser_download_url.starts_with("https://")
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
        "linux" => pick(&|n| n.ends_with(".appimage"))
            .or_else(|| pick(&|n| n.ends_with(".deb")))
            .or_else(|| pick(&|n| n.ends_with(".rpm"))),
        _ => None,
    }
}

pub fn build_update_info(
    current_version: &str,
    release: GithubRelease,
    target_os: &str,
    target_arch: &str,
) -> UpdateInfo {
    let latest_version = normalize_version(&release.tag_name);
    let update_available = !release.draft && is_newer_version(current_version, &latest_version);
    let release_url = safe_https_url(&release.html_url, GITHUB_RELEASES_PAGE_URL);
    let asset = select_asset(&release.assets, target_os, target_arch);
    let download_url = asset
        .map(|a| safe_https_url(&a.browser_download_url, &release_url))
        .unwrap_or_else(|| release_url.clone());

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
        published_at: release.published_at,
        platform: target_os.to_string(),
    }
}

pub async fn check_github_release(current_version: &str) -> Result<UpdateInfo, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("Tunify/{current_version}"))
        .build()
        .map_err(|e| format!("failed to build update HTTP client: {e}"))?;

    let resp = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("could not reach GitHub releases: {e}"))?;

    if resp.status() == StatusCode::NOT_FOUND {
        return Ok(UpdateInfo {
            current_version: current_version.to_string(),
            latest_version: current_version.to_string(),
            update_available: false,
            release_name: format!("v{current_version}"),
            release_notes: String::new(),
            release_url: GITHUB_RELEASES_PAGE_URL.to_string(),
            download_url: GITHUB_RELEASES_PAGE_URL.to_string(),
            asset_name: None,
            published_at: None,
            platform: std::env::consts::OS.to_string(),
        });
    }

    if !resp.status().is_success() {
        return Err(format!("GitHub releases returned HTTP {}", resp.status()));
    }

    let release: GithubRelease = resp
        .json()
        .await
        .map_err(|e| format!("invalid GitHub release payload: {e}"))?;

    Ok(build_update_info(
        current_version,
        release,
        std::env::consts::OS,
        std::env::consts::ARCH,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prereleases() {
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(is_newer_version("0.1.0", "V0.2.0"));
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0"));
        assert!(is_newer_version("0.2.0-alpha.1", "0.2.0-beta.1"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "v0.1.9"));
        assert!(!is_newer_version("0.2.0", "0.2.0-rc.1"));
    }

    #[test]
    fn select_asset_picks_expected_binary_per_platform() {
        let assets = vec![
            ReleaseAsset {
                name: "Tunify_0.2.0_x64-setup.exe".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_x64-setup.exe".into(),
            },
            ReleaseAsset {
                name: "Tunify_0.2.0_x64-setup.exe.sig".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_x64-setup.exe.sig".into(),
            },
            ReleaseAsset {
                name: "Tunify_0.2.0_amd64.AppImage".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_amd64.AppImage".into(),
            },
            ReleaseAsset {
                name: "Tunify_0.2.0_aarch64.dmg".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/Tunify_0.2.0_aarch64.dmg".into(),
            },
            ReleaseAsset {
                name: "app-universal-release.apk".into(),
                browser_download_url: "https://github.com/GokulAnand14/Tunify/releases/download/v0.2.0/app-universal-release.apk".into(),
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
            assets: Vec::new(),
        };

        let info = build_update_info("0.1.0", release, "android", "aarch64");
        assert!(info.update_available);
        assert_eq!(info.latest_version, "0.2.0");
        assert_eq!(info.download_url, info.release_url);
        assert!(info.asset_name.is_none());
    }
}
