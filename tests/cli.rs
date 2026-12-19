use mote_catalog::local::sha256_hex;
use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Command, Output},
};

struct FakePacman {
    root: PathBuf,
    bin: PathBuf,
}

impl FakePacman {
    fn new(name: &str) -> Self {
        let root = env::temp_dir().join(format!(
            "mote-catalog-cli-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let bin = root.join("pacman");
        fs::write(
            &bin,
            r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = "-Si" ]; then
    cat <<'EOF'
Repository      : extra
Name            : foot
Version         : 1.28.0-2
Description     : Wayland terminal emulator
URL             : https://codeberg.org/dnkl/foot
Licenses        : MIT
Depends On      : fcft  fontconfig  libxkbcommon
Download Size   : 327.12 KiB
Installed Size  : 960.00 KiB
EOF
    exit 0
  fi
  if [ "$arg" = "-S" ]; then
    printf 'extra\tfoot\t1.28.0-2\t1048576\nextra\tfcft\t3.3.0-1\t2048\n'
    exit 0
  fi
done
echo "unexpected pacman args: $*" >&2
exit 2
"#,
        )
        .unwrap();
        let mut perms = fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin, perms).unwrap();
        Self { root, bin }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_PACMAN_BIN", &self.bin)
            .output()
            .unwrap()
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "motectl {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for FakePacman {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn info_and_json_include_metadata() {
    let fake = FakePacman::new("info");
    let output = fake.stdout(&["info", "foot", "--json"]);
    assert!(output.contains("\"id\":\"foot\""));
    assert!(output.contains("\"metadata\":[{"));
    assert!(output.contains("\"version\":\"1.28.0-2\""));
    assert!(output.contains("\"licenses\":[\"MIT\"]"));
    assert!(output.contains("\"depends\":[\"fcft\",\"fontconfig\",\"libxkbcommon\"]"));
    assert!(output.contains("\"metadata_error\":null"));

    let plain = fake.stdout(&["info", "foot"]);
    assert!(plain.contains("package: extra/foot 1.28.0-2"));
    assert!(plain.contains("下载 327.12 KiB"));
    assert!(plain.contains("许可 MIT"));
}

#[test]
fn search_and_plan_json() {
    let fake = FakePacman::new("plan");
    let search = fake.stdout(&["search", "备份", "--json"]);
    assert!(search.contains("\"id\":\"vykar\""));
    assert!(search.contains("\"id\":\"restic\""));

    let plan = fake.stdout(&["plan", "foot", "--json"]);
    assert!(plan.contains("\"specs\":[\"extra/foot\"]"));
    assert!(plan.contains("\"preview\":{"));
    assert!(plan.contains("\"total_download_size\":1050624"));
    assert!(plan.contains("\"preview_error\":null"));

    let plain = fake.stdout(&["plan", "foot"]);
    assert_eq!(plain.trim(), "仅预览，不执行安装：extra/foot");
}

#[test]
fn preview_and_pending_gate() {
    let fake = FakePacman::new("preview");
    let preview = fake.stdout(&["preview", "foot", "--json"]);
    assert!(preview.contains("\"total_download_human\":\"1.00 MiB\""));
    assert!(preview.contains("\"name\":\"fcft\""));

    let plain = fake.stdout(&["preview", "foot"]);
    assert!(plain.contains("extra/foot\t1.28.0-2"));
    assert!(plain.contains("共 2 个包，下载 1.00 MiB"));

    let pending = fake.run(&["preview", "vykar"]);
    assert!(!pending.status.success());
    assert!(String::from_utf8_lossy(&pending.stderr).contains("待验证"));
}

#[test]
fn local_manifest_commands_are_read_only_and_validated() {
    let root = env::temp_dir().join(format!(
        "mote-catalog-local-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let config = root.join("config");
    fs::create_dir_all(config.join("mote")).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &config)
            .env("HOME", &root)
            .output()
            .unwrap()
    };

    let empty = run(&["local", "list", "--json"]);
    assert!(empty.status.success());
    let text = String::from_utf8(empty.stdout).unwrap();
    assert!(text.contains("\"packages\":[]"));
    assert!(text.contains("local-packages.toml"));
    assert!(run(&["local", "validate"]).status.success());
    assert!(run(&["local", "show", "missing"]).status.code() == Some(1));

    fs::write(
        config.join("mote/local-packages.toml"),
        r#"version = 1
[[packages]]
id = "hello"
name = "Hello"
source = "aur"
upstream = "owner/hello"
pkgbase = "hello"
status = "installed"
installed_version = "1.0-1"

[[packages]]
id = "gh-tool"
name = "GitHub Tool"
source = "github"
upstream = "owner/gh-tool"
"#,
    )
    .unwrap();
    let list = run(&["local", "list", "--json"]);
    assert!(list.status.success());
    let text = String::from_utf8(list.stdout).unwrap();
    assert!(text.contains("\"id\":\"hello\""));
    assert!(text.contains("\"status\":\"installed\""));
    assert!(text.contains("\"id\":\"gh-tool\""));
    let show = run(&["local", "show", "hello", "--json"]);
    assert!(show.status.success());
    assert!(String::from_utf8(show.stdout)
        .unwrap()
        .contains("\"pkgbase\":\"hello\""));
    assert!(run(&["local", "validate"]).status.success());

    fs::write(
        config.join("mote/local-packages.toml"),
        "version = 1\n[[packages]]\nid = \"bad\"\nname = \"Bad\"\nsource = \"official\"\n",
    )
    .unwrap();
    let invalid = run(&["local", "validate"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("source"));
    assert!(!run(&["local", "list"]).status.success());

    let _ = fs::remove_dir_all(&root);
}

fn temp_root(name: &str) -> PathBuf {
    let root = env::temp_dir().join(format!(
        "mote-catalog-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).unwrap();
    root
}

fn write_pkgbuild(dir: &PathBuf) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("PKGBUILD"),
        "pkgbase=demo\npkgver=1.0\npkgrel=1\n\
depends=('foo>=1' 'bar')\n\
makedepends=(git)\n\
license=(MIT)\n\
source=(\"https://example.invalid/$pkgbase-$pkgver.tar.gz\")\n",
    )
    .unwrap();
}

#[test]
fn review_record_and_remove_manage_manifest() {
    let root = temp_root("local-record");
    let config = root.join("config");
    let pkgdir = root.join("pkg");
    fs::create_dir_all(&config).unwrap();
    write_pkgbuild(&pkgdir);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &config)
            .env("HOME", &root)
            .output()
            .unwrap()
    };

    let review = run(&["local", "review", pkgdir.to_str().unwrap(), "--json"]);
    assert!(review.status.success());
    let text = String::from_utf8(review.stdout).unwrap();
    assert!(text.contains("\"pkgbase\":\"demo\""));
    assert!(text.contains("\"depends\":[\"foo>=1\",\"bar\"]"));
    assert!(text.contains("\"sha256\":\""));
    assert!(text.contains("\"risk\":{\"level\":\"medium\""));
    assert!(text.contains("\"rule\":\"missing-checksums\""));

    let record = run(&[
        "local",
        "record",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--source",
        "local",
        "--json",
    ]);
    assert!(
        record.status.success(),
        "{}",
        String::from_utf8_lossy(&record.stderr)
    );
    let text = String::from_utf8(record.stdout).unwrap();
    assert!(text.contains("\"id\":\"demo\""));
    assert!(text.contains("\"status\":\"review\""));
    let manifest = config.join("mote/local-packages.toml");
    assert!(manifest.exists());
    let mode = fs::metadata(&manifest).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let update = run(&[
        "local",
        "record",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--status",
        "built",
        "--installed-version",
        "1.0-1",
    ]);
    assert!(update.status.success());
    assert!(config.join("mote/local-packages.toml.bak").exists());
    assert!(config.join("mote/local-review/demo/PKGBUILD").exists());
    let list = run(&["local", "list", "--json"]);
    let text = String::from_utf8(list.stdout).unwrap();
    assert!(text.contains("\"status\":\"built\""));
    assert!(text.contains("\"installed_version\":\"1.0-1\""));
    assert!(run(&["local", "validate"]).status.success());

    let same = run(&[
        "local",
        "diff",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--json",
    ]);
    assert!(same.status.success());
    assert!(String::from_utf8(same.stdout)
        .unwrap()
        .contains("\"identical\":true"));

    let pkgbuild = pkgdir.join("PKGBUILD");
    let reviewed = fs::read_to_string(&pkgbuild).unwrap();
    fs::write(&pkgbuild, reviewed.replace("pkgver=1.0", "pkgver=1.1")).unwrap();
    let changed = run(&[
        "local",
        "diff",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--json",
    ]);
    assert!(changed.status.success());
    let text = String::from_utf8(changed.stdout).unwrap();
    assert!(text.contains("\"identical\":false"));
    assert!(text.contains("-pkgver=1.0"));
    assert!(text.contains("+pkgver=1.1"));
    fs::write(&pkgbuild, &reviewed).unwrap();

    let remove = run(&["local", "remove", "demo", "--json"]);
    assert!(remove.status.success());
    assert!(String::from_utf8(remove.stdout)
        .unwrap()
        .contains("\"pkgbase\":\"demo\""));
    assert!(!config.join("mote/local-review/demo").exists());
    let list = run(&["local", "list", "--json"]);
    assert!(String::from_utf8(list.stdout)
        .unwrap()
        .contains("\"packages\":[]"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn build_requires_reviewed_and_uses_isolated_workdir() {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    if unsafe { geteuid() } == 0 {
        return;
    }
    let root = temp_root("local-build");
    let config = root.join("config");
    let cache = root.join("cache");
    let pkgdir = root.join("pkg");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&cache).unwrap();
    write_pkgbuild(&pkgdir);
    let fake_makepkg = root.join("makepkg");
    fs::write(
        &fake_makepkg,
        "#!/bin/sh\nset -eu\nmkdir -p \"$PKGDEST\"\nprintf 'artifact-bytes' > \"$PKGDEST/demo-1.0-1-x86_64.pkg.tar.zst\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&fake_makepkg).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_makepkg, perms).unwrap();
    let fake_bwrap = root.join("bwrap");
    fs::write(
        &fake_bwrap,
        "#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do\n  if [ \"$1\" = \"--\" ]; then shift; break; fi\n  shift\ndone\nexec \"$@\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&fake_bwrap).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_bwrap, perms).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", &cache)
            .env("HOME", &root)
            .env("MOTE_MAKEPKG_BIN", &fake_makepkg)
            .env("MOTE_BWRAP_BIN", &fake_bwrap)
            .output()
            .unwrap()
    };

    let refused = run(&["local", "build", pkgdir.to_str().unwrap(), "--id", "demo"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("reviewed"));

    let dry = run(&[
        "local",
        "build",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--dry-run",
        "--json",
    ]);
    assert!(dry.status.success());
    let text = String::from_utf8(dry.stdout).unwrap();
    assert!(text.contains("\"dry_run\":true"));
    assert!(text.contains("\"artifacts\":[]"));
    assert!(text.contains("mote/build/demo-"));
    assert!(text.contains("--ro-bind"));

    let offline = run(&[
        "local",
        "build",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--dry-run",
        "--offline",
        "--json",
    ]);
    assert!(offline.status.success());
    assert!(String::from_utf8(offline.stdout)
        .unwrap()
        .contains("--unshare-net"));

    let build = run(&[
        "local",
        "build",
        pkgdir.to_str().unwrap(),
        "--id",
        "demo",
        "--reviewed",
        "--json",
    ]);
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let text = String::from_utf8(build.stdout).unwrap();
    assert!(text.contains("\"dry_run\":false"));
    assert!(text.contains("demo-1.0-1-x86_64.pkg.tar.zst"));
    assert!(text.contains("\"size\":14"));
    assert!(!config.join("mote/local-packages.toml").exists());
    assert!(cache.join("mote/build").exists());
    let _ = fs::remove_dir_all(&root);
}

fn write_script(path: &PathBuf, content: &str) {
    fs::write(path, content).unwrap();
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

#[test]
fn local_install_previews_and_installs_with_verified_artifact() {
    let root = temp_root("local-install");
    let config = root.join("config");
    let cache = root.join("cache");
    let pkgdir = root.join("pkg");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&cache).unwrap();
    write_pkgbuild(&pkgdir);
    let pkgbuild_sha = sha256_hex(&fs::read(pkgdir.join("PKGBUILD")).unwrap());
    let artifact = cache
        .join("mote/build")
        .join(format!("demo-{}", &pkgbuild_sha[..12]))
        .join("pkgs/demo-1.0-1-x86_64.pkg.tar.zst");
    fs::create_dir_all(artifact.parent().unwrap()).unwrap();
    fs::write(&artifact, b"artifact-bytes").unwrap();
    let artifact_sha = sha256_hex(b"artifact-bytes");

    let fake_pacman = root.join("pacman");
    write_script(
        &fake_pacman,
        "#!/bin/sh\nfor a in \"$@\"; do\n  if [ \"$a\" = \"-Si\" ]; then echo 'error: target not found: demo' >&2; exit 1; fi\ndone\nfor a in \"$@\"; do\n  if [ \"$a\" = \"--print\" ]; then printf 'demo\\t1.0-1\\n'; exit 0; fi\ndone\nexit 0\n",
    );
    let conflict_pacman = root.join("pacman-conflict");
    write_script(
        &conflict_pacman,
        "#!/bin/sh\nif [ \"$1\" = \"-Si\" ]; then\nprintf 'Repository : extra\\nName : demo\\nVersion : 9.9-1\\n'\nexit 0\nfi\nprintf 'demo\\t1.0-1\\n'\n",
    );
    let log = root.join("pkexec.log");
    let fake_pkexec = root.join("pkexec");
    write_script(
        &fake_pkexec,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$PKEXEC_LOG\"\nexit 0\n",
    );
    let run = |args: &[&str], pacman: &PathBuf| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", &cache)
            .env("HOME", &root)
            .env("MOTE_PACMAN_BIN", pacman)
            .env("MOTE_PKEXEC_BIN", &fake_pkexec)
            .env("PKEXEC_LOG", &log)
            .output()
            .unwrap()
    };

    let record = run(
        &[
            "local",
            "record",
            pkgdir.to_str().unwrap(),
            "--id",
            "demo",
            "--status",
            "built",
            "--artifact-sha256",
            &artifact_sha,
        ],
        &fake_pacman,
    );
    assert!(record.status.success());

    fs::write(&artifact, b"tampered").unwrap();
    let tampered = run(&["local", "install", "demo", "--dry-run"], &fake_pacman);
    assert!(!tampered.status.success());
    assert!(String::from_utf8_lossy(&tampered.stderr).contains("SHA-256"));
    fs::write(&artifact, b"artifact-bytes").unwrap();

    let conflict = run(&["local", "install", "demo"], &conflict_pacman);
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("拒绝"));

    let dry = run(
        &["local", "install", "demo", "--dry-run", "--json"],
        &fake_pacman,
    );
    assert!(dry.status.success());
    let text = String::from_utf8(dry.stdout).unwrap();
    assert!(text.contains("\"dry_run\":true"));
    assert!(text.contains("\"installed\":false"));
    assert!(text.contains("\"name\":\"demo\""));
    assert!(text.contains("\"version\":\"1.0-1\""));
    assert!(!log.exists());

    let install = run(&["local", "install", "demo", "--json"], &fake_pacman);
    assert!(
        install.status.success(),
        "{}",
        String::from_utf8_lossy(&install.stderr)
    );
    let text = String::from_utf8(install.stdout).unwrap();
    assert!(text.contains("\"installed\":true"));
    let log_text = fs::read_to_string(&log).unwrap();
    assert!(log_text.contains("-U"));
    assert!(log_text.contains("--noconfirm"));
    assert!(log_text.contains("demo-1.0-1-x86_64.pkg.tar.zst"));
    let list = run(&["local", "list", "--json"], &fake_pacman);
    let text = String::from_utf8(list.stdout).unwrap();
    assert!(text.contains("\"status\":\"installed\""));
    assert!(text.contains("\"installed_version\":\"1.0-1\""));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn local_fetch_aur_and_github_are_non_executing() {
    let root = temp_root("local-fetch");
    let config = root.join("config");
    let cache = root.join("cache");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&cache).unwrap();
    let fake_git = root.join("git");
    write_script(
        &fake_git,
        r#"#!/bin/sh
if [ "$1" = "clone" ]; then
  dir=""
  is_github=0
  for a in "$@"; do
    dir="$a"
    case "$a" in *github.com*) is_github=1;; esac
  done
  mkdir -p "$dir"
  if [ "$is_github" = 1 ]; then
    echo repo > "$dir/README.md"
  else
    printf 'pkgbase=demo\npkgver=1.0\npkgrel=1\ndepends=(git)\n' > "$dir/PKGBUILD"
  fi
  exit 0
fi
if [ "$1" = "-C" ]; then
  dir="$2"
  case "$3" in
    fetch)
      mkdir -p "$dir"
      if [ ! -f "$dir/PKGBUILD" ] && [ ! -f "$dir/README.md" ]; then
        printf 'pkgbase=demo\n' > "$dir/PKGBUILD"
      fi
      exit 0 ;;
    reset) exit 0 ;;
    rev-parse) echo "0123456789abcdef0123456789abcdef01234567"; exit 0 ;;
  esac
fi
exit 0
"#,
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", &cache)
            .env("HOME", &root)
            .env("MOTE_GIT_BIN", &fake_git)
            .output()
            .unwrap()
    };

    let aur = run(&["local", "fetch-aur", "demo", "--json"]);
    assert!(
        aur.status.success(),
        "{}",
        String::from_utf8_lossy(&aur.stderr)
    );
    let text = String::from_utf8(aur.stdout).unwrap();
    assert!(text.contains("\"source\":\"aur\""));
    assert!(text.contains("\"commit\":\"0123456789abcdef0123456789abcdef01234567\""));
    assert!(text.contains("\"review\":{\"file\":"));
    assert!(text.contains("\"pkgbase\":\"demo\""));
    assert!(cache.join("mote/local-sources/aur/demo/PKGBUILD").is_file());

    // Repeated fetch updates the cache directory through fetch/reset.
    let again = run(&["local", "fetch-aur", "demo"]);
    assert!(again.status.success());
    assert!(String::from_utf8(again.stdout)
        .unwrap()
        .contains("pkgbase: demo"));

    let invalid = run(&["local", "fetch-aur", "../evil"]);
    assert!(!invalid.status.success());

    let github = run(&[
        "local",
        "fetch-github",
        "owner/demo",
        "--ref",
        "v1.0",
        "--json",
    ]);
    assert!(
        github.status.success(),
        "{}",
        String::from_utf8_lossy(&github.stderr)
    );
    let text = String::from_utf8(github.stdout).unwrap();
    assert!(text.contains("\"source\":\"github\""));
    assert!(text.contains("\"pkgbuild\":null"));
    assert!(text.contains("\"review\":null"));
    assert!(cache
        .join("mote/local-sources/github/owner/demo/README.md")
        .is_file());

    let bad_ref = run(&["local", "fetch-github", "owner/demo", "--ref", "-bad"]);
    assert!(!bad_ref.status.success());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn local_check_updates_reports_changes_without_mutating_manifest() {
    let root = temp_root("local-updates");
    let config = root.join("config");
    let cache = root.join("cache");
    let pkgdir = root.join("pkg");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&cache).unwrap();
    write_pkgbuild(&pkgdir);
    let upstream = root.join("upstream-PKGBUILD");
    let recorded = fs::read_to_string(pkgdir.join("PKGBUILD")).unwrap();
    fs::write(&upstream, recorded.replace("pkgver=1.0", "pkgver=2.0")).unwrap();
    let fake_git = root.join("git");
    write_script(
        &fake_git,
        r#"#!/bin/sh
if [ "$1" = "clone" ]; then
  dir=""
  for a in "$@"; do dir="$a"; done
  mkdir -p "$dir"
  cp "$UPSTREAM_PKGBUILD" "$dir/PKGBUILD" || exit 1
  exit 0
fi
if [ "$1" = "-C" ]; then
  case "$3" in
    fetch) mkdir -p "$2"; cp "$UPSTREAM_PKGBUILD" "$2/PKGBUILD" || exit 1; exit 0 ;;
    reset) exit 0 ;;
    rev-parse) echo "feedfacefeedfacefeedfacefeedfacefeedface" ;;
  esac
fi
exit 0
"#,
    );
    let run = |args: &[&str], upstream_path: &PathBuf| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", &cache)
            .env("HOME", &root)
            .env("MOTE_GIT_BIN", &fake_git)
            .env("UPSTREAM_PKGBUILD", upstream_path)
            .output()
            .unwrap()
    };
    assert!(run(
        &[
            "local",
            "record",
            pkgdir.to_str().unwrap(),
            "--id",
            "demo",
            "--source",
            "aur",
            "--status",
            "installed",
            "--installed-version",
            "1.0-1",
        ],
        &upstream
    )
    .status
    .success());
    assert!(run(
        &[
            "local",
            "record",
            pkgdir.to_str().unwrap(),
            "--id",
            "localapp",
            "--source",
            "local",
        ],
        &upstream
    )
    .status
    .success());

    let changed = run(&["local", "check-updates", "--json"], &upstream);
    assert!(
        changed.status.success(),
        "{}",
        String::from_utf8_lossy(&changed.stderr)
    );
    let text = String::from_utf8(changed.stdout).unwrap();
    assert!(text.contains("\"id\":\"demo\""));
    assert!(text.contains("\"pkgbuild_changed\":true"));
    assert!(text.contains("\"version_changed\":true"));
    assert!(text.contains("\"latest_pkgver\":\"2.0\""));
    assert!(text.contains("\"installed_version\":\"1.0-1\""));
    assert!(text.contains("\"note\":\"本地来源，无远程检查\""));
    let manifest = fs::read_to_string(config.join("mote/local-packages.toml")).unwrap();
    assert!(manifest.contains("status = \"installed\""));
    assert!(!manifest.contains("status = \"update\""));

    fs::write(&upstream, &recorded).unwrap();
    let same = run(&["local", "check-updates", "--json"], &upstream);
    assert!(same.status.success());
    let text = String::from_utf8(same.stdout).unwrap();
    assert!(text.contains("\"pkgbuild_changed\":false"));
    assert!(text.contains("\"version_changed\":false"));

    let missing = root.join("missing-PKGBUILD");
    let failed = run(&["local", "check-updates", "--json"], &missing);
    assert!(!failed.status.success());
    assert!(String::from_utf8(failed.stdout)
        .unwrap()
        .contains("\"error\":\""));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_pacman_reports_metadata_error_without_failing_info() {
    let fake = FakePacman::new("missing");
    let output = Command::new(env!("CARGO_BIN_EXE_motectl"))
        .args(["info", "foot", "--json"])
        .env("MOTE_PACMAN_BIN", fake.root.join("does-not-exist"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("\"metadata\":null"));
    assert!(text.contains("\"metadata_error\":\""));
}

#[test]
fn render_flags_preserve_legacy_output_when_piped() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .output()
            .unwrap()
    };
    let base = run(&["search", "备份"]);
    assert!(base.status.success());
    let base_out = String::from_utf8(base.stdout).unwrap();
    assert!(base_out.contains("backup\tvykar\t增量备份与数据恢复\tmote（待验证）"));
    for args in [
        &["search", "备份", "--plain"][..],
        &["search", "备份", "--color=never"][..],
        &["search", "备份", "--ascii"][..],
    ] {
        let out = run(args);
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), base_out);
    }
    let both = run(&["search", "备份", "--json", "--plain"]);
    assert!(!both.status.success());
    assert!(String::from_utf8_lossy(&both.stderr).contains("不能同时使用"));
}

#[test]
fn json_v1_protocol_and_exit_codes() {
    let fake = FakePacman::new("v1");
    let search = fake.run(&["search", "备份", "--format=json-v1"]);
    assert!(search.status.success());
    assert!(search.stderr.is_empty());
    let text = String::from_utf8(search.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"schema\":\"motectl/v1\""));
    assert!(text.contains("\"command\":\"search\""));
    assert!(text.contains("\"status\":\"ok\""));
    assert!(text.contains("\"items\":[{"));
    assert!(text.contains("\"exit_code\":0"));
    assert!(text.contains("\"error\":null"));

    let info = fake.run(&["info", "foot", "--format=json-v1"]);
    assert!(info.status.success());
    assert!(info.stderr.is_empty());
    let text = String::from_utf8(info.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"metadata\":[{"));
    assert!(text.contains("\"version\":\"1.28.0-2\""));
    assert!(text.contains("\"metadata_error\":null"));

    let plan = fake.run(&["plan", "foot", "--format=json-v1"]);
    assert!(plan.status.success());
    let text = String::from_utf8(plan.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"specs\":[\"extra/foot\"]"));
    assert!(!text.contains("\"preview\":"));

    let preview = fake.run(&["preview", "foot", "--format=json-v1"]);
    assert!(preview.status.success());
    let text = String::from_utf8(preview.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"specs\":[\"extra/foot\"]"));
    assert!(text.contains("\"total_download_size\":1050624"));

    let pending = fake.run(&["preview", "vykar", "--format=json-v1"]);
    assert_eq!(pending.status.code(), Some(1));
    assert!(pending.stderr.is_empty());
    let text = String::from_utf8(pending.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"status\":\"error\""));
    assert!(text.contains("\"code\":\"UNVERIFIED\""));

    let conflict = fake.run(&["search", "备份", "--format=json-v1", "--json"]);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(conflict.stderr.is_empty());
    let text = String::from_utf8(conflict.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"code\":\"INVALID_ARGUMENT\""));

    let local = fake.run(&["local", "list", "--format=json-v1"]);
    assert_eq!(local.status.code(), Some(2));
    assert!(local.stderr.is_empty());
    let text = String::from_utf8(local.stdout).unwrap();
    assert!(text.contains("\"code\":\"UNSUPPORTED\""));

    let missing = Command::new(env!("CARGO_BIN_EXE_motectl"))
        .args(["info", "foot", "--format=json-v1"])
        .env("MOTE_PACMAN_BIN", fake.root.join("does-not-exist"))
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(4));
    assert!(missing.stderr.is_empty());
    let text = String::from_utf8(missing.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"status\":\"partial\""));
    assert!(text.contains("\"code\":\"METADATA_UNAVAILABLE\""));
    assert!(text.contains("\"exit_code\":4"));
}

#[test]
fn help_and_version_are_grouped_and_independent() {
    let help = Command::new(env!("CARGO_BIN_EXE_motectl"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("查询"));
    assert!(text.contains("本地软件"));
    assert!(text.contains("--format=json-v1"));
    assert!(text.contains("preview <应用 ID>"));

    let version = Command::new(env!("CARGO_BIN_EXE_motectl"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
    assert!(String::from_utf8(version.stdout)
        .unwrap()
        .starts_with("motectl "));
}

#[test]
fn delegated_config_session_and_recover() {
    let root = temp_root("delegated");
    let marker = root.join("seen");
    let fake = root.join("owner");
    write_script(
        &fake,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$DELEGATED_LOG\"\ntouch \"$DELEGATED_SEEN\"\nif [ \"$1\" = \"fail\" ]; then exit 3; fi\nprintf 'delegated-ok\\n'\n",
    );
    let log = root.join("args.log");
    let run = |args: &[&str], env_key: &str| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env(env_key, &fake)
            .env("DELEGATED_LOG", &log)
            .env("DELEGATED_SEEN", &marker)
            .output()
            .unwrap()
    };

    let config = run(&["config", "info", "--json"], "MOTE_CONFIG_BIN");
    assert!(config.status.success());
    assert!(String::from_utf8_lossy(&config.stdout).contains("delegated-ok"));
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains("info\n"));
    assert!(text.contains("--json\n"));
    assert!(marker.exists());
    fs::remove_file(&log).unwrap();

    let session = run(&["session", "status", "--json"], "MOTE_SESSION_CONTROL_BIN");
    assert!(session.status.success());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains("status\n"));
    assert!(text.contains("--json\n"));
    fs::remove_file(&log).unwrap();

    let recover = run(&["recover", "--dry-run", "--json"], "MOTE_SESSION_CONTROL_BIN");
    assert!(recover.status.success());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains("recover\n"));
    assert!(text.contains("--dry-run\n"));
    assert!(text.contains("--json\n"));

    let failed = run(&["config", "fail"], "MOTE_CONFIG_BIN");
    assert_eq!(failed.status.code(), Some(3));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn doctor_is_read_only_and_reports_untested_tools() {
    let root = temp_root("doctor");
    let db = root.join("db");
    fs::create_dir_all(&db).unwrap();
    let tool = root.join("tool");
    write_script(&tool, "#!/bin/sh\nexit 0\n");
    let run = |args: &[&str], db_path: &PathBuf| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_PACMAN_DB", db_path)
            .env("MOTE_CONFIG_BIN", &tool)
            .env("MOTE_SESSION_CONTROL_BIN", root.join("missing-session-control"))
            .env("MOTE_HW_DIAG_BIN", &tool)
            .output()
            .unwrap()
    };

    let plain = run(&["doctor"], &db);
    assert!(plain.status.success());
    let text = String::from_utf8(plain.stdout).unwrap();
    assert!(text.contains("ok\t软件包数据库\t可读取"));
    assert!(text.contains("ok\t配置 CLI\t"));
    assert!(text.contains("untested\t会话控制\t"));
    assert!(!text.contains('\x1b'));

    let json = run(&["doctor", "--json"], &db);
    assert!(json.status.success());
    let text = String::from_utf8(json.stdout).unwrap();
    assert!(text.contains("\"checks\":[{"));
    assert!(text.contains("\"status\":\"ok\""));
    assert!(text.contains("\"status\":\"untested\""));
    assert!(text.contains("\"name\":\"Mote 目录\""));

    let v1 = run(&["doctor", "--format=json-v1"], &db);
    assert_eq!(v1.status.code(), Some(0));
    assert!(v1.stderr.is_empty());
    let text = String::from_utf8(v1.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"command\":\"doctor\""));
    assert!(text.contains("\"status\":\"ok\""));
    assert!(text.contains("\"exit_code\":0"));

    let missing_db = root.join("missing-db");
    let partial = run(&["doctor", "--format=json-v1"], &missing_db);
    assert_eq!(partial.status.code(), Some(4));
    assert!(partial.stderr.is_empty());
    let text = String::from_utf8(partial.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"status\":\"partial\""));
    assert!(text.contains("\"code\":\"CHECK_ISSUE\""));
    assert!(text.contains("\"exit_code\":4"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn history_reads_pacman_log_and_protocol() {
    let root = temp_root("history");
    let log = root.join("pacman.log");
    fs::write(
        &log,
        "[2026-12-19T04:00:00+0000] [ALPM] installed foo (1.0-1)\n\
[2026-12-19T04:01:00+0000] [ALPM] upgraded foo (1.0-1 -> 1.1-1)\n\
[2026-12-19T04:02:00+0000] [ALPM] removed bar (2.0-1)\n\
[2026-12-19T04:03:00+0000] [ALPM-SCRIPTLET] ignored\n",
    )
    .unwrap();
    let run = |args: &[&str], path: &PathBuf| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_PACMAN_LOG", path)
            .output()
            .unwrap()
    };

    let json = run(&["history", "--limit", "2", "--json"], &log);
    assert!(json.status.success());
    let text = String::from_utf8(json.stdout).unwrap();
    assert!(text.contains("\"events\":["));
    assert!(text.contains("\"action\":\"removed\""));
    assert!(text.contains("\"name\":\"bar\""));
    assert!(text.contains("\"action\":\"upgraded\""));
    assert!(text.contains("\"detail\":\"1.0-1 -> 1.1-1\""));
    assert!(!text.contains("\"installed\""));
    assert!(!text.contains("SCRIPTLET"));

    let plain = run(&["history", "--limit", "2"], &log);
    assert!(plain.status.success());
    let text = String::from_utf8(plain.stdout).unwrap();
    assert!(text.lines().count() == 2);
    assert!(text.contains("2026-12-19T04:02:00+0000\tremoved\tbar\t2.0-1"));
    assert!(!text.contains('\x1b'));

    let v1 = run(&["history", "--format=json-v1"], &log);
    assert_eq!(v1.status.code(), Some(0));
    assert!(v1.stderr.is_empty());
    let text = String::from_utf8(v1.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"command\":\"history\""));
    assert!(text.contains("\"status\":\"ok\""));
    assert!(text.contains("\"exit_code\":0"));

    let bad = run(&["history", "--limit", "0", "--format=json-v1"], &log);
    assert_eq!(bad.status.code(), Some(2));
    assert!(bad.stderr.is_empty());
    let text = String::from_utf8(bad.stdout).unwrap();
    assert!(text.contains("\"code\":\"INVALID_ARGUMENT\""));

    let missing = run(&["history", "--json"], &root.join("missing.log"));
    assert!(missing.status.success());
    assert!(String::from_utf8(missing.stdout)
        .unwrap()
        .contains("\"events\":[]"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn drivers_check_delegates_to_hw_diag() {
    let root = temp_root("drivers");
    let log = root.join("args.log");
    let fake = root.join("mote-hw-diag");
    write_script(
        &fake,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$HW_LOG\"\nexit 0\n",
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_HW_DIAG_BIN", &fake)
            .env("HW_LOG", &log)
            .output()
            .unwrap()
    };
    let check = run(&["drivers", "check", "--root", "/tmp/fake-root", "--wireless-test"]);
    assert!(check.status.success());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains("--root\n"));
    assert!(text.contains("/tmp/fake-root\n"));
    assert!(text.contains("--wireless-test\n"));

    let json = run(&["drivers", "check", "--json"]);
    assert!(!json.status.success());
    assert!(String::from_utf8_lossy(&json.stderr).contains("不支持 --json"));

    let v1 = run(&["drivers", "check", "--format=json-v1"]);
    assert_eq!(v1.status.code(), Some(2));
    assert!(v1.stderr.is_empty());
    assert!(String::from_utf8(v1.stdout)
        .unwrap()
        .contains("\"code\":\"UNSUPPORTED\""));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn install_preview_and_interaction_guard() {
    let fake = FakePacman::new("install-preview");
    let preview = fake.run(&["install", "foot", "--preview", "--json"]);
    assert!(preview.status.success());
    let text = String::from_utf8(preview.stdout).unwrap();
    assert!(text.contains("\"specs\":[\"extra/foot\"]"));
    assert!(text.contains("\"preview\":{"));
    assert!(text.contains("\"total_download_size\":1050624"));

    let plain = fake.run(&["install", "foot", "--preview"]);
    assert!(plain.status.success());
    let text = String::from_utf8(plain.stdout).unwrap();
    assert!(text.contains("extra/foot\t1.28.0-2\t1.00 MiB"));

    let guard = fake.run(&["install", "foot"]);
    assert!(!guard.status.success());
    assert!(String::from_utf8_lossy(&guard.stderr).contains("交互终端"));

    let v1_guard = fake.run(&["install", "foot", "--format=json-v1"]);
    assert_eq!(v1_guard.status.code(), Some(6));
    assert!(v1_guard.stderr.is_empty());
    let text = String::from_utf8(v1_guard.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"code\":\"INTERACTION_REQUIRED\""));

    let v1_preview = fake.run(&["install", "foot", "--preview", "--format=json-v1"]);
    assert_eq!(v1_preview.status.code(), Some(0));
    assert!(String::from_utf8(v1_preview.stdout)
        .unwrap()
        .contains("\"preview\":{"));
}

#[test]
fn remove_preview_and_interaction_guard() {
    let root = temp_root("remove-preview");
    let pacman = root.join("pacman");
    write_script(
        &pacman,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$REMOVE_LOG\"\nfor a in \"$@\"; do\n  if [ \"$a\" = \"--print\" ]; then printf 'foo\\t1.0-1\\nbar\\t2.0-1\\n'; exit 0; fi\ndone\nexit 2\n",
    );
    let log = root.join("args.log");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_PACMAN_BIN", &pacman)
            .env("REMOVE_LOG", &log)
            .output()
            .unwrap()
    };
    let preview = run(&["remove", "foo", "--preview", "--json"]);
    assert!(preview.status.success());
    let text = String::from_utf8(preview.stdout).unwrap();
    assert!(text.contains("\"targets\":[\"foo\"]"));
    assert!(text.contains("\"packages\":[{\"repository\":\"local\",\"name\":\"foo\""));
    assert!(text.contains("\"orphans\":[{\"name\":\"bar\""));
    assert!(fs::read_to_string(&log).unwrap().contains("--recursive\n"));

    let plain = run(&["remove", "foo", "--preview"]);
    assert!(plain.status.success());
    let text = String::from_utf8(plain.stdout).unwrap();
    assert!(text.contains("foo\t1.0-1\n"));
    assert!(text.contains("# orphan\tbar\t2.0-1\n"));

    let guard = run(&["remove", "foo"]);
    assert!(!guard.status.success());
    assert!(String::from_utf8_lossy(&guard.stderr).contains("交互终端"));

    let v1_guard = run(&["remove", "foo", "--format=json-v1"]);
    assert_eq!(v1_guard.status.code(), Some(6));
    assert!(v1_guard.stderr.is_empty());
    assert!(String::from_utf8(v1_guard.stdout)
        .unwrap()
        .contains("\"code\":\"INTERACTION_REQUIRED\""));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn update_preview_is_read_only_and_local() {
    let root = temp_root("update-preview");
    let pacman = root.join("pacman");
    write_script(
        &pacman,
        "#!/bin/sh\nif [ \"$1\" = \"-Qu\" ]; then\n  printf 'linux 7.0.1-1 -> 7.0.2-1\\nfoot 1.28.0-2 -> 1.28.1-1\\n'\n  exit 0\nfi\nexit 2\n",
    );
    let log = root.join("args.log");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_PACMAN_BIN", &pacman)
            .env("UPDATE_LOG", &log)
            .output()
            .unwrap()
    };
    let preview = run(&["update", "--preview", "--json"]);
    assert!(preview.status.success());
    let text = String::from_utf8(preview.stdout).unwrap();
    assert!(text.contains("\"upgrades\":[{"));
    assert!(text.contains("\"name\":\"linux\""));
    assert!(text.contains("\"new_version\":\"7.0.2-1\""));

    let plain = run(&["update", "--preview"]);
    assert!(plain.status.success());
    let text = String::from_utf8(plain.stdout).unwrap();
    assert!(text.contains("linux\t7.0.1-1\t7.0.2-1\n"));

    let v1 = run(&["update", "--preview", "--format=json-v1"]);
    assert_eq!(v1.status.code(), Some(0));
    assert!(String::from_utf8(v1.stdout)
        .unwrap()
        .contains("\"command\":\"update\""));

    let guard = run(&["update"]);
    assert!(!guard.status.success());
    assert!(String::from_utf8_lossy(&guard.stderr).contains("pacman -Syu"));

    let v1_guard = run(&["update", "--format=json-v1"]);
    assert_eq!(v1_guard.status.code(), Some(2));
    assert!(String::from_utf8(v1_guard.stdout)
        .unwrap()
        .contains("\"code\":\"INVALID_ARGUMENT\""));
    assert!(!log.exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn status_and_performance_are_read_only() {
    let root = temp_root("status-performance");
    let db = root.join("db");
    fs::create_dir_all(db.join("foo")).unwrap();
    fs::create_dir_all(db.join("bar")).unwrap();
    fs::write(db.join("foo/desc"), "%NAME%\nfoo\n").unwrap();
    fs::write(db.join("bar/desc"), "%NAME%\nbar\n").unwrap();
    let proc_root = root.join("proc");
    fs::create_dir_all(&proc_root).unwrap();
    fs::write(
        proc_root.join("meminfo"),
        "MemTotal:       4194304 kB\nMemAvailable:   2097152 kB\n",
    )
    .unwrap();
    fs::write(proc_root.join("loadavg"), "0.12 0.34 0.56 1/100 1234\n").unwrap();

    let run = |args: &[&str], db_path: &PathBuf, tool: Option<&PathBuf>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_motectl"));
        command
            .args(args)
            .env("MOTE_PACMAN_DB", db_path)
            .env("MOTE_PROC_ROOT", &proc_root)
            .env("MOTE_MEASURE_SESSION_BIN", root.join("missing-measure"));
        if let Some(tool) = tool {
            command.env("MOTE_MEASURE_SESSION_BIN", tool);
        }
        command.output().unwrap()
    };

    let status = run(&["status", "--json"], &db, None);
    assert!(status.status.success());
    let text = String::from_utf8(status.stdout).unwrap();
    assert!(text.contains("\"fields\":[{"));
    assert!(text.contains("可读取 · 2 个本地包"));
    assert!(text.contains("\"name\":\"Mote 目录\""));

    let status_v1 = run(&["status", "--format=json-v1"], &db, None);
    assert_eq!(status_v1.status.code(), Some(0));
    assert!(status_v1.stderr.is_empty());
    let text = String::from_utf8(status_v1.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"command\":\"status\""));
    assert!(text.contains("\"status\":\"ok\""));
    assert!(text.contains("\"package_db_readable\":true"));

    let missing_status = run(&["status", "--format=json-v1"], &root.join("missing-db"), None);
    assert_eq!(missing_status.status.code(), Some(4));
    let text = String::from_utf8(missing_status.stdout).unwrap();
    assert!(text.contains("\"status\":\"partial\""));
    assert!(text.contains("DATABASE_UNAVAILABLE"));

    let performance = run(&["performance", "--json"], &db, None);
    assert!(performance.status.success());
    let text = String::from_utf8(performance.stdout).unwrap();
    assert!(text.contains("\"memory_total_bytes\":4294967296"));
    assert!(text.contains("\"memory_available_bytes\":2147483648"));
    assert!(text.contains("\"load_1m\":0.12"));
    assert!(text.contains("\"measure_session\":false"));

    let plain = run(&["performance"], &db, None);
    assert!(plain.status.success());
    let text = String::from_utf8(plain.stdout).unwrap();
    assert!(text.contains("内存总量\t4.00 GiB"));
    assert!(text.contains("# warning\t基础只读快照"));
    assert!(!text.contains('\x1b'));

    let perf_v1 = run(&["performance", "--format=json-v1"], &db, None);
    assert_eq!(perf_v1.status.code(), Some(4));
    let text = String::from_utf8(perf_v1.stdout).unwrap();
    assert!(text.contains("\"status\":\"partial\""));
    assert!(text.contains("MEASURE_SESSION_UNAVAILABLE"));

    let tool = root.join("measure-session");
    write_script(&tool, "#!/bin/sh\nexit 0\n");
    let perf_v1_ok = run(&["performance", "--format=json-v1"], &db, Some(&tool));
    assert_eq!(perf_v1_ok.status.code(), Some(0));
    assert!(String::from_utf8(perf_v1_ok.stdout)
        .unwrap()
        .contains("\"status\":\"ok\""));

    let no_proc = temp_root("no-proc");
    let failed = Command::new(env!("CARGO_BIN_EXE_motectl"))
        .args(["performance", "--format=json-v1"])
        .env("MOTE_PROC_ROOT", &no_proc)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(7));
    assert!(String::from_utf8(failed.stdout)
        .unwrap()
        .contains("\"code\":\"BACKEND_ERROR\""));
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&no_proc);
}

#[test]
fn delegated_json_v1_wraps_owner_output_and_errors() {
    let root = temp_root("delegated-v1");
    let fake = root.join("owner");
    write_script(
        &fake,
        "#!/bin/sh\nif [ \"$1\" = \"fail\" ] || [ \"$1\" = \"set\" ] || [ \"$1\" = \"validate\" ]; then echo 'owner failed' >&2; exit 3; fi\nif [ \"$1\" = \"deny\" ]; then echo 'denied' >&2; exit 126; fi\nprintf '{\"owner\":\"ok\"}\\n'\n",
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_motectl"))
            .args(args)
            .env("MOTE_CONFIG_BIN", &fake)
            .env("MOTE_SESSION_CONTROL_BIN", &fake)
            .output()
            .unwrap()
    };

    let ok = run(&["config", "info", "--format=json-v1"]);
    assert_eq!(ok.status.code(), Some(0));
    assert!(ok.stderr.is_empty());
    let text = String::from_utf8(ok.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"command\":\"config\""));
    assert!(text.contains("\"status\":\"ok\""));
    assert!(text.contains("\"data\":{\"owner\":\"ok\"}"));

    let fail = run(&["config", "set", "appearance.mode", "dark", "--format=json-v1"]);
    assert_eq!(fail.status.code(), Some(7));
    assert!(fail.stderr.is_empty());
    let text = String::from_utf8(fail.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.contains("\"code\":\"OWNER_FAILED\""));
    assert!(text.contains("\"write_state\":\"unknown\""));

    let read_fail = run(&["config", "validate", "--format=json-v1"]);
    assert_eq!(read_fail.status.code(), Some(7));
    let text = String::from_utf8(read_fail.stdout).unwrap();
    assert!(text.contains("\"write_state\":\"none\""));

    let deny = run(&["session", "deny", "--format=json-v1"]);
    assert_eq!(deny.status.code(), Some(6));
    assert!(deny.stderr.is_empty());
    let text = String::from_utf8(deny.stdout).unwrap();
    assert!(text.contains("\"code\":\"AUTHORIZATION_REQUIRED\""));

    let recover = run(&["recover", "--dry-run", "--format=json-v1"]);
    assert_eq!(recover.status.code(), Some(0));
    assert!(String::from_utf8(recover.stdout)
        .unwrap()
        .contains("\"command\":\"recover\""));
    let _ = fs::remove_dir_all(&root);
}
