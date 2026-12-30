use std::path::Path;

use super::{Env, docker_compose, relative, stored_settings, valid_port};

#[test]
fn ports_are_digits_between_1_and_65535() {
    for (text, ok) in [
        ("3000", true),
        ("1", true),
        ("65535", true),
        ("0", false),
        ("65536", false),
        ("-1", false),
        ("+80", false),
        ("80a", false),
        ("", false),
    ] {
        assert_eq!(valid_port(text).is_ok(), ok, "{text:?}");
    }
    assert_eq!(valid_port("x").unwrap_err().to_string(), "Invalid port: x");
}

#[test]
fn relative_paths_climb_out_of_the_common_prefix() {
    for (from, to, expected) in [
        ("/a/b", "/a/b/c/d.md", "c/d.md"),
        ("/a/b", "/a/x/d.md", "../x/d.md"),
        ("/a/b", "/x/d.md", "../../x/d.md"),
        ("/a/b", "/a/b", ""),
    ] {
        assert_eq!(
            relative(Path::new(from), Path::new(to)),
            Path::new(expected),
            "{from} -> {to}"
        );
    }
}

#[test]
fn an_upgrade_keeps_the_stored_settings_and_falls_back_to_the_defaults() {
    let stored = stored_settings(&Env::parse(
        "PORT=3300\nGATEWAY_PORT=4300\nPUBLIC_URL=https://bauherr.example\n",
    ));
    assert_eq!(
        (
            stored.port.as_str(),
            stored.gateway_port.as_str(),
            stored.public_url.as_str()
        ),
        ("3300", "4300", "https://bauherr.example")
    );
    let bare = stored_settings(&Env::parse("PORT=3300\n"));
    assert_eq!(
        (bare.gateway_port.as_str(), bare.public_url.as_str()),
        ("4000", "http://localhost:3300")
    );
    assert_eq!(
        stored_settings(&Env::default()).public_url,
        "http://localhost:3000"
    );
}

#[test]
fn seed_mounts_the_key_files_and_runs_the_admin_seed_in_the_app_container() {
    let command = super::seed_command(&super::SeedInstallArgs {
        dir: "bauherr".into(),
        anthropic_key_file: None,
        admin_password_file: Some("/tmp/pw".into()),
    })
    .unwrap();
    assert_eq!(
        command.join(" "),
        "run --rm --no-deps -T -v /tmp/pw:/run/admin-password:ro \
         -e BAUHERR_ADMIN_PASSWORD_FILE=/run/admin-password \
         -e BAUHERR_ADMIN_EMAIL -e GITHUB_TOKEN app bauherr seed admin"
    );
}

#[test]
fn compose_reads_the_port_from_the_dotenv_file_not_from_the_image() {
    let command = docker_compose(Path::new("/srv/bauherr"));

    let port = command
        .get_envs()
        .find(|(name, _)| *name == "PORT")
        .map(|(_, value)| value);
    assert_eq!(port, Some(None));
}
