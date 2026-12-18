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
