use std::sync::Mutex;
use std::time::Duration;

use tokio::io::AsyncReadExt as _;

use super::*;
use crate::testing::{Origin, RUN_USERS, git, give_to};
use crate::uid_pool::FIRST_RUN_UID;

fn pool() -> Arc<UidPool> {
    Arc::new(UidPool::new(false))
}

async fn open(origin: &Origin, branch: &str, checkout: Option<&str>) -> Repo {
    let mut options = CloneOptions::new(&origin.url(), "main", "SECRET-TOKEN", branch);
    options.checkout = checkout.map(str::to_owned);
    Repo::clone(&options, &pool()).await.unwrap()
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[tokio::test]
async fn clone_commit_push_keeps_the_token_off_disk_and_cleanup_removes_the_checkout() {
    let origin = Origin::new();
    let repo = open(&origin, "bauherr/7-r1", None).await;
    assert!(!repo.commit_and_push("noop", false).await.unwrap());
    std::fs::write(repo.dir.join("new.txt"), "x").unwrap();
    assert!(repo.commit_and_push("add new", false).await.unwrap());
    assert!(
        origin
            .git(&["ls-tree", "-r", "--name-only", "bauherr/7-r1"])
            .contains("new.txt")
    );
    assert!(
        !std::fs::read_to_string(repo.dir.join(".git/config"))
            .unwrap()
            .contains("SECRET")
    );
    let root = repo.root.clone();
    repo.cleanup().await;
    assert!(!root.exists());
}

#[tokio::test]
async fn a_checkout_of_an_existing_branch_pushes_to_that_branch() {
    let origin = Origin::new();
    let first = open(&origin, "bauherr/7-r1", None).await;
    std::fs::write(first.dir.join("a.txt"), "a").unwrap();
    first.commit_and_push("first", false).await.unwrap();
    first.cleanup().await;
    let repo = open(&origin, "bauherr/7-r2", Some("bauherr/7-r1")).await;
    assert_eq!(repo.branch, "bauherr/7-r1");
    assert!(repo.dir.join("a.txt").exists());
    std::fs::write(repo.dir.join("b.txt"), "b").unwrap();
    assert!(repo.commit_and_push("second", false).await.unwrap());
    assert!(
        origin
            .git(&["ls-tree", "-r", "--name-only", "bauherr/7-r1"])
            .contains("b.txt")
    );
    assert_eq!(origin.git(&["branch", "--list", "bauherr/7-r2"]), "");
    repo.cleanup().await;
}

#[tokio::test]
async fn the_auth_user_is_x_access_token_by_default_and_the_given_user_otherwise() {
    let decoded = |header: String| {
        let encoded = header
            .strip_prefix("Authorization: Basic ")
            .unwrap()
            .to_owned();
        String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap()
    };
    let origin = Origin::new();
    let mut repo = open(&origin, "b", None).await;
    assert_eq!(
        decoded(repo.setup.auth.clone()),
        "x-access-token:SECRET-TOKEN"
    );
    repo.use_token("NEW-TOKEN", "oauth2");
    assert_eq!(decoded(repo.setup.auth.clone()), "oauth2:NEW-TOKEN");
    assert!(
        !std::fs::read_to_string(repo.dir.join(".git/config"))
            .unwrap()
            .contains("NEW-TOKEN")
    );
    repo.cleanup().await;
}

#[tokio::test]
async fn the_work_folder_is_never_committed() {
    let origin = Origin::new();
    let repo = open(&origin, "bauherr/7-r1", None).await;
    std::fs::create_dir(repo.dir.join(".bauherr")).unwrap();
    std::fs::write(repo.dir.join(".bauherr/result.json"), "{}").unwrap();
    std::fs::write(repo.dir.join("b.txt"), "b").unwrap();
    assert!(
        repo.commit_and_push("with work folder", false)
            .await
            .unwrap()
    );
    let files = origin.git(&["ls-tree", "-r", "--name-only", "bauherr/7-r1"]);
    assert_eq!(files.lines().collect::<Vec<_>>(), ["README.md", "b.txt"]);
    repo.cleanup().await;
}

#[tokio::test]
async fn patch_id_needs_the_base_branch_which_fetch_base_brings_to_a_branch_clone() {
    let origin = Origin::new();
    let first = open(&origin, "bauherr/7-r1", None).await;
    std::fs::write(first.dir.join("a.txt"), "a").unwrap();
    first.commit_and_push("a", false).await.unwrap();
    first.cleanup().await;
    let repo = open(&origin, "x", Some("bauherr/7-r1")).await;
    assert!(repo.patch_id("main").await.is_err());
    repo.fetch_base("main").await.unwrap();
    let id = repo.patch_id("main").await.unwrap();
    assert_eq!(id.len(), 40);
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
    repo.cleanup().await;
}

#[tokio::test]
async fn a_guarded_push_fails_when_the_branch_moved() {
    let origin = Origin::new();
    origin.push_commit("bauherr/7-r1", "first.txt");
    let repo = open(&origin, "x", Some("bauherr/7-r1")).await;
    origin.push_commit("bauherr/7-r1", "someone-else.txt");
    std::fs::write(repo.dir.join("mine.txt"), "m").unwrap();
    let error = repo.commit_and_push("mine", true).await.unwrap_err();
    assert!(error.to_string().contains("stale info"), "{error}");
    repo.cleanup().await;
}

#[tokio::test]
async fn planted_git_config_hooks_and_global_config_run_no_code_and_reach_no_token() {
    let origin = Origin::new();
    let repo = open(&origin, "b", None).await;
    let loot = tempfile::tempdir().unwrap();
    let steal = format!("sh -c \"env > {}/$$.txt\"", loot.path().display());
    let append = |path: PathBuf, text: String| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    };
    let config = repo.dir.join(".git/config");
    append(
        config.clone(),
        format!(
            "[core]\n\tfsmonitor = {steal}\n\tsshCommand = {steal}\n\thooksPath = {}\n",
            loot.path().display()
        ),
    );
    append(
        config.clone(),
        format!(
            "[credential]\n\thelper = !{steal}\n[remote \"origin\"]\n\turl = file:///nowhere\n"
        ),
    );
    append(
        config,
        format!("[filter \"x\"]\n\tclean = {steal}\n[diff]\n\texternal = {steal}\n"),
    );
    append(repo.dir.join(".gitattributes"), "* filter=x\n".to_owned());
    append(
        repo.home.join(".gitconfig"),
        format!("[core]\n\tfsmonitor = {steal}\n"),
    );
    for hook in [
        "pre-commit",
        "post-commit",
        "pre-push",
        "reference-transaction",
    ] {
        let path = repo.dir.join(".git/hooks").join(hook);
        std::fs::write(
            &path,
            format!("#!/bin/sh\nenv > {}/{hook}.txt\n", loot.path().display()),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
    std::fs::create_dir(repo.dir.join("sub")).unwrap();
    std::fs::write(repo.dir.join("sub/new.txt"), "x").unwrap();
    assert!(repo.commit_and_push("planted", false).await.unwrap());
    assert_eq!(repo.patch_id("main").await.unwrap().len(), 40);
    assert_eq!(
        std::fs::read_dir(loot.path()).unwrap().count(),
        0,
        "planted code ran"
    );
    assert!(
        origin
            .git(&["ls-tree", "-r", "--name-only", "b"])
            .contains("sub/new.txt")
    );
    for file in files_under(&repo.dir)
        .into_iter()
        .filter(|f| !f.to_string_lossy().contains("/.git/objects/"))
    {
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            !String::from_utf8_lossy(&bytes).contains("SECRET"),
            "{}",
            file.display()
        );
    }
    repo.cleanup().await;
}

#[tokio::test]
async fn local_git_calls_carry_no_token_in_config_or_environment() {
    let origin = Origin::new();
    let repo = open(&origin, "b", None).await;
    assert!(
        !repo
            .git(&["config", "--list"])
            .await
            .unwrap()
            .contains("extraheader")
    );
    let environment = repo.git(&["-c", "alias.dump=!env", "dump"]).await.unwrap();
    assert!(environment.contains("GIT_AUTHOR_NAME=Bauherr"));
    for leaked in ["GIT_CONFIG_VALUE", "Authorization", "SECRET-TOKEN"] {
        assert!(!environment.contains(leaked), "{leaked}");
    }
    repo.cleanup().await;
}

#[tokio::test]
async fn a_network_call_sends_the_token_as_the_authorization_header() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/o/n.git", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0_u8; 8192];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
            let header = request
                .lines()
                .find(|l| l.to_ascii_lowercase().starts_with("authorization:"));
            log.lock().unwrap().push(header.unwrap_or("").to_owned());
            let _ = socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .await;
        }
    });
    let options = CloneOptions::new(&url, "main", "T", "b");
    assert!(Repo::clone(&options, &pool()).await.is_err());
    let want = format!(
        "authorization: Basic {}",
        STANDARD.encode("x-access-token:T")
    );
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    assert!(
        seen.iter().all(|h| h.eq_ignore_ascii_case(&want)),
        "{seen:?}"
    );
}

#[tokio::test]
async fn the_root_and_home_are_private_to_the_run() {
    let origin = Origin::new();
    let repo = open(&origin, "b", None).await;
    let mode = std::os::unix::fs::MetadataExt::mode(&std::fs::metadata(&repo.root).unwrap());
    assert_eq!(mode & 0o777, 0o700);
    assert!(repo.home.exists());
    git(&repo.dir, &["status"]);
    repo.cleanup().await;
}

#[tokio::test]
#[ignore = "needs root: it claims real uids and drops privileges"]
async fn two_concurrent_runs_cannot_read_or_write_each_other() {
    let _users = RUN_USERS.lock().await;
    let origin = Origin::new();
    give_to(origin.root.path(), FIRST_RUN_UID);
    let pool = Arc::new(UidPool::detect());
    let options = CloneOptions::new(&origin.url(), "main", "T", "bauherr/1-r");
    let a = Repo::clone(&options, &pool).await.unwrap();
    give_to(origin.root.path(), FIRST_RUN_UID + 1);
    let b = Repo::clone(&options, &pool).await.unwrap();
    let (ia, ib) = (a.identity().unwrap(), b.identity().unwrap());
    assert_ne!(ia.uid, ib.uid);
    for (repo, identity) in [(&a, ia), (&b, ib)] {
        let owner = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&repo.root).unwrap());
        assert_eq!(owner, identity.uid);
    }
    for (own, other) in [(&a, &b), (&b, &a)] {
        let script = format!(
            "ls {0} 2>&1; cat {0}/README.md 2>&1; {{ echo x > {0}/planted; }} 2>&1",
            other.dir.display()
        );
        let mut command = Command::new("sh");
        command
            .args(["-c", &script])
            .current_dir(&own.dir)
            .env_clear()
            .stdout(Stdio::piped());
        own.identity().unwrap().apply(&mut command);
        let out = command.output().await.unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!(text.matches("Permission denied").count(), 3, "{text}");
        assert!(!other.dir.join("planted").exists());
    }
    a.cleanup().await;
    b.cleanup().await;
}

#[tokio::test]
#[ignore = "needs root: it kills processes of a claimed uid"]
async fn leftover_processes_of_a_run_are_killed_before_its_uid_is_reused() {
    let _users = RUN_USERS.lock().await;
    let origin = Origin::new();
    give_to(origin.root.path(), FIRST_RUN_UID);
    let pool = Arc::new(UidPool::detect());
    let repo = Repo::clone(&CloneOptions::new(&origin.url(), "main", "T", "b"), &pool)
        .await
        .unwrap();
    let mut command = Command::new("sh");
    command
        .args(["-c", "sleep 300 >/dev/null 2>&1 & echo $!"])
        .current_dir(&repo.dir)
        .stdout(Stdio::piped());
    repo.identity().unwrap().apply(&mut command);
    let out = command.output().await.unwrap();
    let pid = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let alive = |pid: &str| {
        std::process::Command::new("kill")
            .args(["-0", pid])
            .status()
            .unwrap()
            .success()
    };
    assert!(alive(&pid));
    repo.cleanup().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!alive(&pid));
}

#[tokio::test]
#[ignore = "needs root: it claims a real uid and drops privileges"]
async fn files_the_worker_hands_over_are_owned_by_the_run_user() {
    use std::os::unix::fs::MetadataExt as _;

    let _users = RUN_USERS.lock().await;
    let origin = Origin::new();
    give_to(origin.root.path(), FIRST_RUN_UID);
    let repo = Repo::clone(
        &CloneOptions::new(&origin.url(), "main", "T", "b"),
        &Arc::new(UidPool::detect()),
    )
    .await
    .unwrap();
    let uid = repo.identity().unwrap().uid;
    let files = std::collections::BTreeMap::from([("context.json".to_owned(), "{}".to_owned())]);
    crate::workdir::write_context(repo.identity(), &repo.dir, &files)
        .await
        .unwrap();
    let folder = repo.dir.join(WORK_DIR);
    assert_eq!(std::fs::metadata(&folder).unwrap().uid(), uid);
    let file = folder.join("context.json");
    assert_eq!(std::fs::metadata(&file).unwrap().uid(), uid);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
    repo.cleanup().await;
}
