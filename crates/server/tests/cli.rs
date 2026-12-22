#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bauherr_server::cli::{
    Docker, Host, Settings, System, preflight, project_name, read_env, render_compose,
    write_project,
};

fn tmp() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "bauherr-cli-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn settings(port: &str, gateway_port: &str) -> Settings {
    Settings {
        port: port.into(),
        gateway_port: gateway_port.into(),
        public_url: format!("http://localhost:{port}"),
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_compose_pins_the_image_and_describes_the_rust_processes() {
    let out = render_compose("1.2.3");
    for needle in [
        "image: ghcr.io/getbauherr/bauherr:1.2.3",
        "agentgateway:v1.8.1@sha256:",
        "ENCRYPTION_KEY: ${ENCRYPTION_KEY:?",
        r#"ports: ["${PORT:-3000}:3000"]"#,
        r#"ports: ["127.0.0.1:${GATEWAY_PORT:-4000}:4000"]"#,
        "GATEWAY_PORT: ${GATEWAY_PORT:-4000}",
        "command: [bauherr, migrate]",
        "command: [bauherr, serve]",
        "command: [bauherr, worker]",
        "test: [CMD, bauherr, healthcheck]",
        "SECRET_KEY: ${SECRET_KEY:-}",
        "PAYLOAD_SECRET: ${PAYLOAD_SECRET:-}",
        "grep -q worker /proc/1/cmdline",
    ] {
        assert!(out.contains(needle), "missing {needle}");
    }
    for needle in [
        "build:",
        "container_name",
        "_FILE",
        "__VERSION__",
        "BAUHERR_VERSION",
        "poller",
        "bun",
        "node",
        "PAYLOAD_SECRET_FILE",
        "\"0.0.0.0:",
        "\"${GATEWAY_PORT:-4000}:4000\"",
        "54330",
    ] {
        assert!(!out.contains(needle), "unexpected {needle}");
    }
    let worker = &out[out.find("\n  worker:").unwrap()..];
    assert!(worker.contains("migrate: {condition: service_completed_successfully}"));
    assert!(!worker.contains("app: {condition"));
    for service in ["init", "db", "gateway", "migrate", "app", "worker"] {
        assert!(
            out.contains(&format!("\n  {service}:\n")),
            "no service {service}"
        );
    }
}

#[test]
fn writing_a_project_makes_a_private_env_file_and_keeps_it_on_a_rerun() {
    let dir = tmp();
    let first = write_project(&dir, "1.2.3", &settings("3100", "4100")).unwrap();
    assert_eq!(mode(&dir.join(".env")), 0o600);
    let secret = first.get("SECRET_KEY").unwrap();
    assert!(secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(secret, first.get("ENCRYPTION_KEY").unwrap());
    assert!(first.get("PAYLOAD_SECRET").is_none());

    let path = dir.join(".env");
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("OIDC_ISSUER=https://idp\n");
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

    let second = write_project(&dir, "1.2.4", &settings("3200", "4100")).unwrap();
    for key in ["SECRET_KEY", "ENCRYPTION_KEY", "COMPOSE_PROJECT_NAME"] {
        assert_eq!(second.get(key), first.get(key), "{key}");
    }
    let env = read_env(&dir).unwrap();
    assert_eq!(env.get("PORT"), Some("3200"));
    assert_eq!(env.get("GATEWAY_PORT"), Some("4100"));
    assert_eq!(env.get("OIDC_ISSUER"), Some("https://idp"));
    assert_eq!(mode(&dir.join(".env")), 0o600);
    assert!(
        fs::read_to_string(dir.join("compose.yaml"))
            .unwrap()
            .contains("bauherr:1.2.4")
    );
    for file in [
        "deploy/gateway/config.yaml.tmpl",
        "deploy/db-init.sql",
        "deploy/gateway/catalogs/anthropic.json",
        "deploy/gateway/catalogs/greenpt.json",
    ] {
        assert!(dir.join(file).is_file(), "{file}");
    }
}

#[test]
fn an_older_install_keeps_its_payload_secret_and_gets_the_default_gateway_port() {
    let dir = tmp();
    fs::write(
        dir.join(".env"),
        "PORT=3300\nPUBLIC_URL=http://localhost:3300\nPAYLOAD_SECRET=a\nENCRYPTION_KEY=b\nOIDC_ISSUER=https://idp\n",
    )
    .unwrap();
    let rerender = |dir: &Path| {
        let gateway = read_env(dir)
            .unwrap()
            .get("GATEWAY_PORT")
            .unwrap_or("4000")
            .to_owned();
        write_project(dir, "1.2.4", &settings("3300", &gateway)).unwrap()
    };
    let env = rerender(&dir);
    assert_eq!(env.get("GATEWAY_PORT"), Some("4000"));
    assert_eq!(env.get("PAYLOAD_SECRET"), Some("a"));
    assert_eq!(env.get("ENCRYPTION_KEY"), Some("b"));
    assert_eq!(env.get("SECRET_KEY"), None);
    assert_eq!(env.get("OIDC_ISSUER"), Some("https://idp"));

    let path = dir.join(".env");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("GATEWAY_PORT=4000", "GATEWAY_PORT=4010");
    fs::write(&path, text).unwrap();
    assert_eq!(rerender(&dir).get("GATEWAY_PORT"), Some("4010"));
}

#[test]
fn the_project_name_differs_per_install_dir() {
    let name = project_name(Path::new("/a/Bauherr"));
    let (slug, hash) = name.split_once('-').unwrap();
    assert_eq!(slug, "bauherr");
    assert!(hash.len() == 6 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(
        project_name(Path::new("/a/bauherr")),
        project_name(Path::new("/b/bauherr"))
    );
}

struct Stub {
    docker: fn(&[&str]) -> Docker,
    busy: Vec<u16>,
}

impl Host for Stub {
    fn docker(&self, args: &[&str]) -> Docker {
        (self.docker)(args)
    }
    fn port_free(&self, port: u16) -> bool {
        !self.busy.contains(&port)
    }
}

fn ok(_: &[&str]) -> Docker {
    Docker::Exit(0)
}

fn failure(host: &Stub) -> String {
    preflight(host, 3000, 4000, false).unwrap_err().to_string()
}

#[test]
fn preflight_explains_missing_docker_daemon_compose_and_busy_ports() {
    let missing = Stub {
        docker: |_| Docker::Missing,
        busy: vec![],
    };
    assert!(failure(&missing).contains("not installed"));
    let no_daemon = Stub {
        docker: |args| {
            if args[0] == "info" {
                Docker::Exit(1)
            } else {
                Docker::Exit(0)
            }
        },
        busy: vec![],
    };
    assert!(failure(&no_daemon).contains("daemon is not reachable"));
    let no_compose = Stub {
        docker: |args| {
            if args[0] == "compose" {
                Docker::Exit(1)
            } else {
                Docker::Exit(0)
            }
        },
        busy: vec![],
    };
    assert!(failure(&no_compose).contains("Compose v2"));
    let busy = Stub {
        docker: ok,
        busy: vec![3000],
    };
    assert_eq!(
        failure(&busy),
        "Port 3000 is already in use. Pick another with --port."
    );
}

#[test]
fn preflight_names_the_gateway_flag_and_skips_ports_of_the_own_stack() {
    let busy = Stub {
        docker: ok,
        busy: vec![4000],
    };
    assert_eq!(
        failure(&busy),
        "Port 4000 is already in use. Pick another with --gateway-port."
    );
    let both = Stub {
        docker: ok,
        busy: vec![3000, 4000],
    };
    preflight(&both, 3000, 4000, true).unwrap();
}

#[test]
fn a_port_with_a_listener_is_not_free() {
    let listener = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(!System.port_free(port));
    drop(listener);
    assert!(System.port_free(port));
}

#[test]
fn a_port_with_an_ipv6_listener_is_not_free() {
    let Ok(listener) = std::net::TcpListener::bind(("::", 0)) else {
        return;
    };
    let port = listener.local_addr().unwrap().port();
    assert!(!System.port_free(port));
}

#[test]
fn the_installed_compose_environment_starts_the_server_config() {
    use clap::{CommandFactory, Parser};
    let out = render_compose("1.2.3");
    let section = out
        .split("  environment:\n")
        .nth(1)
        .unwrap()
        .split("\nservices:")
        .next()
        .unwrap();
    let command = bauherr_server::config::Config::command();
    let mut args = vec!["bauherr".to_owned()];
    let mut fed = 0;
    for line in section.lines() {
        let Some((key, value)) = line.trim().split_once(": ") else {
            continue;
        };
        let value = value.trim_start_matches("&gwdb ");
        let value = match value.strip_prefix("${") {
            Some(inner) => {
                let inner = inner.trim_end_matches('}');
                match inner.split_once(":-") {
                    Some((_, default)) => default.to_owned(),
                    None => "x".repeat(8),
                }
            }
            None => value.to_owned(),
        };
        let Some(arg) = command
            .get_arguments()
            .find(|arg| arg.get_env().is_some_and(|env| env == key))
        else {
            continue;
        };
        args.push(format!("--{}={value}", arg.get_long().unwrap()));
        fed += 1;
    }
    assert!(fed >= 10, "only {fed} variables matched a setting");
    bauherr_server::config::Config::try_parse_from(args).unwrap();
}
