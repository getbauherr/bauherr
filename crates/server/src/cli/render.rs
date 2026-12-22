use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::{CliError, Result, io};

const COMPOSE: &str = include_str!("compose.yaml");
const DB_INIT: &str = include_str!("../../../../deploy/db-init.sql");
const GATEWAY_CONFIG: &str = include_str!("../../../../deploy/gateway/config.yaml.tmpl");
const CATALOGS: [(&str, &str); 2] = [
    (
        "anthropic.json",
        include_str!("../../../../deploy/gateway/catalogs/anthropic.json"),
    ),
    (
        "greenpt.json",
        include_str!("../../../../deploy/gateway/catalogs/greenpt.json"),
    ),
];

const ENV_FILE: &str = ".env";

/// The version this binary installs: the release version the image sets in `BAUHERR_VERSION`, else the crate's.
#[must_use]
pub fn version() -> String {
    std::env::var("BAUHERR_VERSION")
        .ok()
        .filter(|version| !version.is_empty() && version != "dev")
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// The installed `compose.yaml`: the image pinned to `version`.
#[must_use]
pub fn render_compose(version: &str) -> String {
    COMPOSE.replace("__VERSION__", version)
}

/// Compose project name derived from the install dir; the path hash keeps two `bauherr` dirs apart.
#[must_use]
pub fn project_name(dir: &Path) -> String {
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_start_matches(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit());
    let slug = if slug.is_empty() { "bauherr" } else { slug };
    let digest = Sha256::digest(dir.to_string_lossy().as_bytes());
    format!("{slug}-{}", hex(&digest[..3]))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| CliError::Message(format!("no random bytes available: {error}")))?;
    Ok(hex(&bytes))
}

/// The `KEY=value` lines of an env file, in file order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Env(Vec<(String, String)>);

impl Env {
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut env = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let mut chars = key.chars();
            let valid = chars
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
            if valid {
                env.set(key, value);
            }
        }
        env
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(name, _)| name == key) {
            Some(entry) => value.clone_into(&mut entry.1),
            None => self.0.push((key.to_owned(), value.to_owned())),
        }
    }

    fn has(&self, key: &str) -> bool {
        self.get(key).is_some_and(|value| !value.is_empty())
    }

    fn render(&self) -> String {
        self.0.iter().fold(String::new(), |mut out, (key, value)| {
            let _ = writeln!(out, "{key}={value}");
            out
        })
    }
}

/// Reads the env file of an install; an absent file is an empty env.
pub fn read_env(dir: &Path) -> Result<Env> {
    match fs::read_to_string(dir.join(ENV_FILE)) {
        Ok(text) => Ok(Env::parse(&text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Env::default()),
        Err(error) => Err(io("read the env file")(error)),
    }
}

/// The settings `init` asks for.
pub struct Settings {
    pub port: String,
    pub gateway_port: String,
    pub public_url: String,
}

/// Merges `settings` over the existing env file (unknown keys survive). Secrets are generated only when absent:
/// `SECRET_KEY` is skipped while an older install still has a `PAYLOAD_SECRET`. The file ends up mode 600.
pub fn write_env(dir: &Path, settings: &Settings) -> Result<Env> {
    let mut env = read_env(dir)?;
    if !env.has("COMPOSE_PROJECT_NAME") {
        env.set("COMPOSE_PROJECT_NAME", &project_name(dir));
    }
    env.set("PORT", &settings.port);
    env.set("GATEWAY_PORT", &settings.gateway_port);
    env.set("PUBLIC_URL", &settings.public_url);
    if !env.has("SECRET_KEY") && !env.has("PAYLOAD_SECRET") {
        env.set("SECRET_KEY", &secret()?);
    }
    if !env.has("ENCRYPTION_KEY") {
        env.set("ENCRYPTION_KEY", &secret()?);
    }
    let path = dir.join(ENV_FILE);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .map_err(io("write the env file"))?;
    std::io::Write::write_all(&mut file, env.render().as_bytes())
        .map_err(io("write the env file"))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .map_err(io("protect the env file"))?;
    Ok(env)
}

/// Writes `compose.yaml`, `deploy/` and the env file into `dir`.
pub fn write_project(dir: &Path, version: &str, settings: &Settings) -> Result<Env> {
    let catalogs = dir.join("deploy/gateway/catalogs");
    fs::create_dir_all(&catalogs).map_err(io("create the install folder"))?;
    let write =
        |path: &Path, text: &str| fs::write(path, text).map_err(io("write the install files"));
    write(&dir.join("compose.yaml"), &render_compose(version))?;
    write(&dir.join("deploy/db-init.sql"), DB_INIT)?;
    write(&dir.join("deploy/gateway/config.yaml.tmpl"), GATEWAY_CONFIG)?;
    for (name, text) in CATALOGS {
        write(&catalogs.join(name), text)?;
    }
    write_env(dir, settings)
}
