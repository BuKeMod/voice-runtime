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
    pub llm: LlmConfig,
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
            llm: LlmConfig::from_env()?,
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
        Err(_) => Err(format!("Invalid {name}")),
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

pub(crate) const DEFAULT_LLM_TOTAL: Duration = Duration::from_secs(120);

pub enum LlmConfig {
    Mock,
    OpenAi(Box<OpenAiConfig>),
}

pub struct OpenAiConfig {
    pub stream: bool,
    pub(crate) base_url: reqwest::Url,
    pub model: String,
    pub authorization: Option<axum::http::HeaderValue>,
    pub system_prompt: String,
    pub max_tokens: usize,
    pub max_reply_chars: usize,
    pub chunk_chars: usize,
    pub connect_timeout: Duration,
    pub first_token_timeout: Duration,
    pub idle_timeout: Duration,
    pub total_timeout: Duration,
}

impl LlmConfig {
    fn from_env() -> Result<Self, String> {
        match setting::<String>("VOICE_LLM_PROVIDER", "mock".into())?.as_str() {
            "mock" => Ok(Self::Mock),
            "openai" => Ok(Self::OpenAi(Box::new(OpenAiConfig::from_env()?))),
            _ => Err("Invalid VOICE_LLM_PROVIDER".into()),
        }
    }
}

impl OpenAiConfig {
    fn from_env() -> Result<Self, String> {
        let base_url = endpoint(
            &setting("VOICE_LLM_BASE_URL", String::new())?,
            setting("VOICE_LLM_ALLOW_EXTERNAL", false)?,
            &setting("VOICE_LLM_API_KEY", String::new())?,
        )?;
        let model = setting("VOICE_LLM_MODEL", String::new())?;
        if model.trim().is_empty() || model.contains(char::is_control) {
            return Err("Invalid VOICE_LLM_MODEL".into());
        }
        let prompt = setting::<String>("VOICE_LLM_SYSTEM_PROMPT",
            "Answer in Thai by default. Allow English technical terms and use another language when requested. Keep spoken answers concise and avoid Markdown.".into())?;
        if !(1..=2000).contains(&prompt.trim().chars().count()) {
            return Err("Invalid VOICE_LLM_SYSTEM_PROMPT".into());
        }
        let seconds = |name, default| number(name, default, 1, 300).map(Duration::from_secs);
        Ok(Self {
            stream: setting("VOICE_LLM_STREAM", true)?,
            base_url: base_url.0,
            authorization: base_url.1,
            model: model.trim().into(),
            system_prompt: prompt.trim().into(),
            max_tokens: number("VOICE_LLM_MAX_TOKENS", 256, 1, 4096)?,
            max_reply_chars: number("VOICE_LLM_MAX_REPLY_CHARS", 500, 1, 4000)?,
            chunk_chars: number("VOICE_LLM_CHUNK_CHARS", 80, 1, 500)?,
            connect_timeout: seconds("VOICE_LLM_CONNECT_TIMEOUT_SECS", 5)?,
            first_token_timeout: seconds("VOICE_LLM_FIRST_TOKEN_TIMEOUT_SECS", 30)?,
            idle_timeout: seconds("VOICE_LLM_IDLE_TIMEOUT_SECS", 15)?,
            total_timeout: seconds("VOICE_LLM_TOTAL_TIMEOUT_SECS", DEFAULT_LLM_TOTAL.as_secs())?,
        })
    }
}

pub(crate) fn endpoint(
    raw: &str,
    allow_external: bool,
    key: &str,
) -> Result<(reqwest::Url, Option<axum::http::HeaderValue>), String> {
    use axum::http::{HeaderValue, Uri};
    use std::net::IpAddr;

    const INVALID: &str = "Invalid VOICE_LLM_BASE_URL";
    let url = raw.parse::<Uri>().map_err(|_| INVALID)?;
    let authority = url.authority().ok_or(INVALID)?;
    let host = authority.host();
    if !matches!(url.scheme_str(), Some("http" | "https"))
        || raw.contains(['?', '#', '\\'])
        || authority.as_str().contains(['@', '%'])
        || host.is_empty()
        || (authority.as_str() != host && !matches!(authority.port_u16(), Some(1..)))
    {
        return Err(INVALID.into());
    }
    let ip = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
        .parse::<IpAddr>();
    let url = reqwest::Url::parse(raw).map_err(|_| INVALID)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(INVALID.into());
    }
    if let Ok(ip) = ip
        && ip.is_loopback()
    {
        if url
            .host_str()
            .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
            != Some(ip)
        {
            return Err(INVALID.into());
        }
    } else {
        if !allow_external || url.scheme() != "https" {
            return Err(
                "External LLM endpoints require HTTPS and VOICE_LLM_ALLOW_EXTERNAL=true".into(),
            );
        }
        if key.is_empty() {
            return Err("External LLM endpoints require VOICE_LLM_API_KEY".into());
        }
    }
    if key.is_empty() {
        return Ok((url, None));
    }
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Invalid VOICE_LLM_API_KEY".into());
    }
    let mut authorization =
        HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| "Invalid VOICE_LLM_API_KEY")?;
    authorization.set_sensitive(true);
    Ok((url, Some(authorization)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_literal_loopback_bypasses_external_consent() {
        for url in ["http://127.0.0.1:8080/v1", "https://[::1]/v1"] {
            assert!(endpoint(url, false, "").unwrap().1.is_none());
        }
        for url in [
            "https://localhost",
            "https://127.0.0.1.example",
            "https://192.168.1.1",
            "https://example.org",
        ] {
            assert!(endpoint(url, false, "secret").is_err());
            assert!(endpoint(url, true, "").is_err());
            let auth = endpoint(url, true, "secret").unwrap().1.unwrap();
            assert!(auth.is_sensitive());
            assert_eq!(auth, "Bearer secret");
            assert!(!format!("{auth:?}").contains("secret"));
        }
        for url in [
            "http://example.org",
            "ftp://127.0.0.1",
            "https://secret@127.0.0.1",
            "https://example.org/?secret",
            "https://example.org/#secret",
            "http://127.0.0.1:99999",
        ] {
            assert!(
                !endpoint(url, true, "secret")
                    .unwrap_err()
                    .contains("secret")
            );
        }
        assert!(endpoint("https://example.org", true, "secret\n").is_err());
    }
}
