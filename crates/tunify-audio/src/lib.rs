pub mod cache;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod desktop;

#[cfg(any(target_os = "android", target_os = "ios"))]
pub mod mobile;

pub use cache::{AudioCache, CacheError, LocalProxyServer, StreamTarget};
