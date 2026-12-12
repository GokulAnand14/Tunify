pub mod cache;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod desktop;

pub use cache::{AudioCache, CacheError, LocalProxyServer, StreamTarget};
