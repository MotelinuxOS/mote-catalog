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
