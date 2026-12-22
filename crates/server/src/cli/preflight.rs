use std::io::ErrorKind;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::process::{Command, Stdio};

use super::{CliError, Result};

/// What running `docker <args>` came to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Docker {
    Exit(i32),
    Missing,
}

/// The machine the checks ask.
pub trait Host {
    fn docker(&self, args: &[&str]) -> Docker;
    fn port_free(&self, port: u16) -> bool;
}

/// The real machine.
pub struct System;

impl Host for System {
    fn docker(&self, args: &[&str]) -> Docker {
        match Command::new("docker")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(status) => Docker::Exit(status.code().unwrap_or(-1)),
            Err(_) => Docker::Missing,
        }
    }

    fn port_free(&self, port: u16) -> bool {
        let v6_busy = TcpListener::bind((Ipv6Addr::UNSPECIFIED, port))
            .is_err_and(|error| error.kind() == ErrorKind::AddrInUse);
        !v6_busy && TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok()
    }
}

fn check_docker(host: &dyn Host) -> Result<()> {
    if host.docker(&["--version"]) == Docker::Missing {
        return Err(CliError::Message(
            "Docker is not installed or not on PATH. Install Docker: https://docs.docker.com/get-docker/".into(),
        ));
    }
    if host.docker(&["info"]) != Docker::Exit(0) {
        return Err(CliError::Message(
            "The Docker daemon is not reachable. Start Docker (Desktop) and retry.".into(),
        ));
    }
    if host.docker(&["compose", "version"]) != Docker::Exit(0) {
        return Err(CliError::Message(
            "Docker Compose v2 is missing. Install the compose plugin: https://docs.docker.com/compose/install/".into(),
        ));
    }
    Ok(())
}

/// Fails before anything is written when Docker, Compose or a port is unusable. `skip_port` is set when this
/// install's own stack already holds the ports.
pub fn preflight(host: &dyn Host, port: u16, gateway_port: u16, skip_port: bool) -> Result<()> {
    check_docker(host)?;
    if skip_port {
        return Ok(());
    }
    if !host.port_free(port) {
        return Err(CliError::Message(format!(
            "Port {port} is already in use. Pick another with --port."
        )));
    }
    if !host.port_free(gateway_port) {
        return Err(CliError::Message(format!(
            "Port {gateway_port} is already in use. Pick another with --gateway-port."
        )));
    }
    Ok(())
}
