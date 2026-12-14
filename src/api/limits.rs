//! Per-client and per-principal rate limits for the API (milestone R4).
//!
//! Fixed windows in memory: enough for one bot process and cheap to reason
//! about. Keys are client IPs and principal identities (never raw tokens), and
//! the map drops expired entries instead of growing without bound.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Above this many keys the limiter drops expired entries.
const MAX_KEYS: usize = 10_000;

#[derive(Debug, Clone, Copy)]
struct Window {
    started: Instant,
    count: u32,
}

/// Fixed-window limiter keyed by client.
#[derive(Debug)]
pub struct RateLimiter {
    max: u32,
    window: Duration,
    entries: Mutex<HashMap<String, Window>>,
}

impl RateLimiter {
    /// Allow `max` requests per `window` for each key.
    #[must_use]
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            max,
            window,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Count one request for `key`; on rejection return the seconds to wait.
    ///
    /// # Errors
    ///
    /// Returns the seconds to wait when `key` already used `max` requests in
    /// the current window.
    pub fn check(&self, key: &str) -> Result<(), u64> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        let entry = entries.entry(key.to_owned()).or_insert(Window {
            started: now,
            count: 0,
        });
        if now.duration_since(entry.started) >= self.window {
            *entry = Window {
                started: now,
                count: 0,
            };
        }
        if entry.count >= self.max {
            let retry = self
                .window
                .as_secs()
                .saturating_sub(now.duration_since(entry.started).as_secs())
                .max(1);
            return Err(retry);
        }
        entry.count += 1;
        if entries.len() > MAX_KEYS {
            entries.retain(|_, entry| now.duration_since(entry.started) < self.window);
        }
        Ok(())
    }
}

/// Limits applied to one API request.
#[derive(Debug)]
pub struct Limits {
    per_token: RateLimiter,
    per_ip: RateLimiter,
}

impl Limits {
    /// Build both limiters for the same window.
    #[must_use]
    pub fn new(per_token: u32, per_ip: u32, window: Duration) -> Self {
        Self {
            per_token: RateLimiter::new(per_token, window),
            per_ip: RateLimiter::new(per_ip, window),
        }
    }

    /// Count one request from a client address.
    ///
    /// # Errors
    ///
    /// Returns the seconds to wait when the address is over its limit.
    pub fn check_ip(&self, ip: &str) -> Result<(), u64> {
        self.per_ip.check(ip)
    }

    /// Count one request from an authenticated principal.
    ///
    /// # Errors
    ///
    /// Returns the seconds to wait when the principal is over its limit.
    pub fn check_token(&self, key: &str) -> Result<(), u64> {
        self.per_token.check(key)
    }
}

impl Default for Limits {
    fn default() -> Self {
        // One window per minute: enough for the app's polls and events.
        Self::new(120, 300, Duration::from_secs(60))
    }
}

#[cfg(test)]
mod tests {
    use super::RateLimiter;
    use std::time::Duration;

    #[test]
    fn limits_a_key_until_the_window_ends() {
        let limiter = RateLimiter::new(2, Duration::from_millis(80));
        assert!(limiter.check("key").is_ok());
        assert!(limiter.check("key").is_ok());
        assert!(limiter.check("key").is_err());
        // Other keys are independent.
        assert!(limiter.check("other").is_ok());
        std::thread::sleep(Duration::from_millis(100));
        assert!(limiter.check("key").is_ok());
    }

    #[test]
    fn reports_the_seconds_to_wait() {
        let limiter = RateLimiter::new(1, Duration::from_secs(30));
        assert!(limiter.check("key").is_ok());
        let retry = limiter.check("key").unwrap_err();
        assert!((1..=30).contains(&retry), "{retry}");
    }
}
