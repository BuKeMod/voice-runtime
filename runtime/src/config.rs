use std::{env, net::SocketAddr, path::PathBuf, str::FromStr, time::Duration};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub queue_capacity: usize,
    pub body_bytes: usize,
    pub request_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            queue_capacity: 4,
            body_bytes: 2 * 1024 * 1024,
            request_timeout: Duration::from_secs(30),
        }
    }
}

pub struct Config {
    pub bind: SocketAddr,
    pub assets: PathBuf,
    pub node: PathBuf,
    pub phonemizer: PathBuf,
    pub limits: Limits,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let defaults = Limits::default();
        let queue_capacity = number("VOICE_QUEUE_CAPACITY", defaults.queue_capacity, 1, 64)?;
        let body_bytes = number(
            "VOICE_MAX_BODY_BYTES",
            defaults.body_bytes,
            1024,
            8 * 1024 * 1024,
        )?;
        let request_secs = number("VOICE_REQUEST_TIMEOUT_SECS", 30, 1, 300)?;
        Ok(Self {
            bind: setting(
                "VOICE_BIND",
                "127.0.0.1:8080".parse().expect("default socket address"),
            )?,
            assets: path("VOICE_ASSETS", ".phase0"),
            node: path("VOICE_NODE", "node"),
            phonemizer: path("VOICE_G2P_SCRIPT", "scripts/thai-g2p.mjs"),
            limits: Limits {
                queue_capacity,
                body_bytes,
                request_timeout: Duration::from_secs(request_secs),
            },
        })
    }
}

fn setting<T: FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(value) => value.parse().map_err(|_| format!("Invalid {name}")),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

fn number<T>(name: &str, default: T, lo: T, hi: T) -> Result<T, String>
where
    T: FromStr + PartialOrd + std::fmt::Display,
{
    let value = setting(name, default)?;
    if value < lo || value > hi {
        return Err(format!("{name} must be between {lo} and {hi}"));
    }
    Ok(value)
}

fn path(name: &str, default: &str) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}
