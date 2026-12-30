//! The former npm CLI: installing and running a Bauherr stack with Docker Compose, and `pack lint`.

mod lint;
mod preflight;
mod render;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::Args;

pub use lint::{Finding, STACK_TERMS, avoid_terms, format_findings, lint_pack};
pub use preflight::{Docker, Host, System, preflight};
pub use render::{
    Env, Settings, project_name, read_env, render_compose, version, write_env, write_project,
};

/// A message for the person at the terminal.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("{0}")]
    Message(String),
    #[error("cannot {what}: {cause}")]
    Io {
        what: &'static str,
        cause: std::io::Error,
    },
}

pub type Result<T> = std::result::Result<T, CliError>;

fn io(what: &'static str) -> impl FnOnce(std::io::Error) -> CliError {
    move |cause| CliError::Io { what, cause }
}

/// Prints a failed command as `bauherr: <message>` and exits 1.
pub fn finish(result: Result<()>) -> anyhow::Result<()> {
    if let Err(error) = result {
        eprintln!("bauherr: {error}");
        std::process::exit(1);
    }
    Ok(())
}

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(CliError::Message(message.into()))
}

/// Where an install lives and what to ask for.
#[derive(Args, Debug, Clone)]
pub struct InstallArgs {
    /// The install folder.
    #[arg(long, default_value = "bauherr")]
    pub dir: PathBuf,
    #[arg(long)]
    pub port: Option<String>,
    /// Loopback port of the gateway.
    #[arg(long)]
    pub gateway_port: Option<String>,
    /// The address people open; a public one enables webhooks.
    #[arg(long)]
    pub url: Option<String>,
    /// Take the defaults instead of asking.
    #[arg(short, long)]
    pub yes: bool,
}

/// `down` also deletes the data with `--volumes`.
#[derive(Args, Debug, Clone)]
pub struct DownArgs {
    #[arg(long, default_value = "bauherr")]
    pub dir: PathBuf,
    /// Delete the data of the stack too.
    #[arg(long)]
    pub volumes: bool,
}

/// Folder argument of `status`.
#[derive(Args, Debug, Clone)]
pub struct DirArgs {
    #[arg(long, default_value = "bauherr")]
    pub dir: PathBuf,
}

/// The install folder and the key files of `seed`.
#[derive(Args, Debug, Clone)]
pub struct SeedInstallArgs {
    #[arg(long, default_value = "bauherr")]
    pub dir: PathBuf,
    /// A file that holds the Anthropic API key.
    #[arg(long)]
    pub anthropic_key_file: Option<PathBuf>,
    /// A file that holds the password of the Admin.
    #[arg(long)]
    pub admin_password_file: Option<PathBuf>,
}

/// What `pack lint` reads.
#[derive(Args, Debug, Clone)]
pub struct PackArgs {
    #[arg(long, default_value = "pack")]
    pub pack: PathBuf,
    /// The glossary whose Avoid terms are checked.
    #[arg(long, default_value = "CONTEXT.md")]
    pub context: PathBuf,
}

fn absolute(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path).map_err(io("resolve a path"))
}

const UP: [&str; 4] = ["up", "-d", "--wait", "--remove-orphans"];

/// `docker compose` for the stack in `dir`. The stack's port comes from its dotenv file alone: the image sets `PORT`
/// for `serve`, and compose would read that before the file.
fn docker_compose(dir: &Path) -> Command {
    let mut command = Command::new("docker");
    command
        .arg("compose")
        .arg("--project-directory")
        .arg(dir)
        .env_remove("PORT");
    command
}

fn compose(dir: &Path, args: &[&str]) -> Result<()> {
    let status = docker_compose(dir)
        .args(args)
        .status()
        .map_err(io("run docker"))?;
    if status.success() {
        return Ok(());
    }
    let exit = status
        .code()
        .map_or_else(|| "signal".to_owned(), |code| code.to_string());
    fail(format!("docker compose {} failed (exit {exit})", args[0]))
}

fn installed(dir: &Path) -> bool {
    dir.join("compose.yaml").exists()
}

fn own_stack_running(dir: &Path) -> bool {
    installed(dir)
        && docker_compose(dir)
            .args(["ps", "-q", "app"])
            .output()
            .is_ok_and(|out| !String::from_utf8_lossy(&out.stdout).trim().is_empty())
}

fn ask(question: &str, default: &str) -> Result<String> {
    print!("{question} [{default}] ");
    std::io::stdout().flush().map_err(io("write the prompt"))?;
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(io("read the answer"))?;
    let answer = answer.trim();
    Ok(if answer.is_empty() { default } else { answer }.to_owned())
}

fn valid_port(text: &str) -> Result<u16> {
    match text.parse::<u16>() {
        Ok(port) if port >= 1 && text.bytes().all(|b| b.is_ascii_digit()) => Ok(port),
        _ => fail(format!("Invalid port: {text}")),
    }
}

fn choose_settings(args: &InstallArgs) -> Result<Settings> {
    let old = read_env(&args.dir)?;
    let pick = |question: &str, default: &str| {
        if args.yes {
            Ok(default.to_owned())
        } else {
            ask(question, default)
        }
    };
    let port = pick(
        "Port",
        args.port
            .as_deref()
            .or_else(|| old.get("PORT"))
            .unwrap_or("3000"),
    )?;
    valid_port(&port)?;
    let gateway_port = pick(
        "Gateway port (loopback, for session cost)",
        args.gateway_port
            .as_deref()
            .or_else(|| old.get("GATEWAY_PORT"))
            .unwrap_or("4000"),
    )?;
    valid_port(&gateway_port)?;
    if gateway_port == port {
        return fail("--port and --gateway-port must differ");
    }
    let default_url = args
        .url
        .clone()
        .or_else(|| old.get("PUBLIC_URL").map(str::to_owned))
        .unwrap_or_else(|| format!("http://localhost:{port}"));
    let public_url = pick(
        "Public URL (localhost = polling mode, a public URL enables webhooks)",
        &default_url,
    )?;
    Ok(Settings {
        port,
        gateway_port,
        public_url,
    })
}

fn open_browser(url: &str) {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    let _ = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn start(dir: &Path, version: &str, settings: &Settings, host: &dyn Host) -> Result<()> {
    preflight(
        host,
        valid_port(&settings.port)?,
        valid_port(&settings.gateway_port)?,
        own_stack_running(dir),
    )?;
    write_project(dir, version, settings)?;
    compose(dir, &UP)?;
    println!(
        "\nBauherr {version} is running: {}\nFiles and secrets: {} (env file mode 600)",
        settings.public_url,
        dir.display()
    );
    Ok(())
}

/// Writes the install files with fresh secrets and starts the stack.
pub fn init(args: &InstallArgs) -> Result<()> {
    let dir = absolute(&args.dir)?;
    let settings = choose_settings(&InstallArgs {
        dir: dir.clone(),
        ..args.clone()
    })?;
    start(&dir, &version(), &settings, &System)?;
    if !args.yes {
        open_browser(&settings.public_url);
    }
    Ok(())
}

fn require_install(dir: &Path, shown: &Path) -> Result<()> {
    if installed(dir) {
        return Ok(());
    }
    fail(format!(
        "No Bauherr install in {}. Run: bauherr init --dir {}",
        dir.display(),
        shown.display()
    ))
}

/// Starts an installed stack; installs with the defaults when there is none.
pub fn up(args: &InstallArgs) -> Result<()> {
    let dir = absolute(&args.dir)?;
    if !installed(&dir) {
        return init(&InstallArgs {
            yes: true,
            ..args.clone()
        });
    }
    compose(&dir, &UP)
}

/// Stops the stack.
pub fn down(args: &DownArgs) -> Result<()> {
    let dir = absolute(&args.dir)?;
    require_install(&dir, &args.dir)?;
    compose(
        &dir,
        if args.volumes {
            &["down", "-v"]
        } else {
            &["down"]
        },
    )
}

/// Shows the containers of the stack.
pub fn status(args: &DirArgs) -> Result<()> {
    let dir = absolute(&args.dir)?;
    require_install(&dir, &args.dir)?;
    compose(&dir, &["ps"])
}

/// Rewrites the install files for this version, keeping ports, URL and secrets, and restarts the stack.
pub fn upgrade(args: &DirArgs) -> Result<()> {
    let dir = absolute(&args.dir)?;
    require_install(&dir, &args.dir)?;
    start(
        &dir,
        &version(),
        &stored_settings(&read_env(&dir)?),
        &System,
    )
}

/// Creates the Admin and the first Workspace inside the installed stack. `BAUHERR_ADMIN_EMAIL` and
/// `GITHUB_TOKEN` are handed through from the caller's environment.
pub fn seed(args: &SeedInstallArgs) -> Result<()> {
    let dir = absolute(&args.dir)?;
    require_install(&dir, &args.dir)?;
    let run = seed_command(args)?;
    compose(&dir, &run.iter().map(String::as_str).collect::<Vec<_>>())
}

fn seed_command(args: &SeedInstallArgs) -> Result<Vec<String>> {
    let mut run: Vec<String> = ["run", "--rm", "--no-deps", "-T"].map(str::to_owned).into();
    for (file, name, target) in [
        (
            &args.anthropic_key_file,
            "ANTHROPIC_API_KEY_FILE",
            "/run/anthropic-key",
        ),
        (
            &args.admin_password_file,
            "BAUHERR_ADMIN_PASSWORD_FILE",
            "/run/admin-password",
        ),
    ] {
        if let Some(file) = file {
            let mount = format!("{}:{target}:ro", absolute(file)?.display());
            run.extend([
                "-v".to_owned(),
                mount,
                "-e".to_owned(),
                format!("{name}={target}"),
            ]);
        }
    }
    let tail = [
        "-e",
        "BAUHERR_ADMIN_EMAIL",
        "-e",
        "GITHUB_TOKEN",
        "app",
        "bauherr",
        "seed",
        "admin",
    ];
    run.extend(tail.map(str::to_owned));
    Ok(run)
}

fn stored_settings(old: &Env) -> Settings {
    let port = old.get("PORT").unwrap_or("3000").to_owned();
    Settings {
        public_url: old
            .get("PUBLIC_URL")
            .map_or_else(|| format!("http://localhost:{port}"), str::to_owned),
        gateway_port: old.get("GATEWAY_PORT").unwrap_or("4000").to_owned(),
        port,
    }
}

fn relative(from: &Path, to: &Path) -> PathBuf {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in common..from.len() {
        out.push("..");
    }
    for part in &to[common..] {
        out.push(part);
    }
    out
}

/// Checks a pack folder; findings come back as one error.
pub fn pack_lint(args: &PackArgs) -> Result<()> {
    let cwd = std::env::current_dir().map_err(io("read the working folder"))?;
    let findings = lint_pack(&absolute(&args.pack)?, &args.context)?;
    if findings.is_empty() {
        println!("pack lint: ok");
        return Ok(());
    }
    let shown: Vec<Finding> = findings
        .into_iter()
        .map(|finding| {
            let file = relative(&cwd, &absolute(&finding.file)?);
            Ok(Finding {
                file: if file.as_os_str().is_empty() {
                    finding.file
                } else {
                    file
                },
                ..finding
            })
        })
        .collect::<Result<_>>()?;
    fail(format!(
        "pack lint: {} finding(s)\n{}",
        shown.len(),
        format_findings(&shown)
    ))
}

#[cfg(test)]
mod tests;
