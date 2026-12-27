//! `scripts/install.sh` from end to end, for macOS and both Linux ways, on either
//! system: the PATH holds only the few tools the script needs and stand-ins for
//! `uname`, `sudo`, `hdiutil`, `apt-get` and `ls`, so nothing is installed or mounted
//! and the real `sudo` cannot be found.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const TOOLS: [&str; 14] = [
    "sh", "grep", "head", "mktemp", "rm", "cp", "cut", "mkdir", "chmod", "tar", "gzip", "install", "cat",
    "touch",
];

fn found(tool: &str) -> Option<PathBuf> {
    ["/bin", "/usr/bin", "/sbin", "/usr/sbin"]
        .iter()
        .map(|d| Path::new(d).join(tool))
        .find(|p| p.exists())
}

struct Machine {
    root: PathBuf,
}

impl Machine {
    fn new(tag: &str, os: &str, arch: &str) -> Self {
        let root = std::env::temp_dir().join(format!("micmic-install-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["bin", "dist", "home", "tmp"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let m = Self { root };
        let sum = ["sha256sum", "shasum"].into_iter().find(|t| found(t).is_some());
        for t in TOOLS.into_iter().chain(sum) {
            std::os::unix::fs::symlink(found(t).expect(t), m.root.join("bin").join(t)).unwrap();
        }
        m.stub("uname", &format!(r#"[ "$1" = -m ] && echo {arch} || echo {os}"#));
        // Notes what it was asked to run, and runs nothing.
        m.stub("sudo", r#"echo "sudo $*" >>"$LOG""#);
        m.stub("id", "echo staff admin");
        // Unpacking a package gives the binary at its place inside it.
        m.stub(
            "pkgutil",
            r#"echo "pkgutil $1" >>"$LOG"
mkdir -p "$3/Payload/usr/local/bin"
echo binary >"$3/Payload/usr/local/bin/micmic""#,
        );
        // Attaching makes the package appear at the mount point.
        m.stub(
            "hdiutil",
            r#"echo "hdiutil $1" >>"$LOG"
[ "$1" = attach ] || exit 0
while [ "$1" != -mountpoint ]; do shift; done
touch "$2/micmic.pkg""#,
        );
        m
    }

    fn stub(&self, name: &str, body: &str) {
        let p = self.root.join("bin").join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A release with these files and their true checksums.
    fn release(&self, files: &[&str]) {
        let dist = self.root.join("dist");
        let mut sums = String::new();
        for f in files {
            if !dist.join(f).exists() {
                std::fs::write(dist.join(f), format!("package {f}")).unwrap();
            }
            let tool = found("shasum");
            let out = match &tool {
                Some(t) => Command::new(t).args(["-a", "256"]).arg(dist.join(f)).output(),
                None => Command::new("sha256sum").arg(dist.join(f)).output(),
            }
            .unwrap();
            let sum = String::from_utf8_lossy(&out.stdout);
            sums += &format!("{}  {f}\n", sum.split_whitespace().next().unwrap());
        }
        std::fs::write(dist.join("SHA256SUMS"), sums).unwrap();
    }

    fn in_home(&self) -> bool {
        self.root.join("home/.local/bin/micmic").exists()
    }

    fn install(&self) -> Output {
        self.install_with(&[])
    }

    fn install_with(&self, env: &[(&str, &str)]) -> Output {
        Command::new(self.root.join("bin/sh"))
            .arg(format!("{}/scripts/install.sh", env!("CARGO_MANIFEST_DIR")))
            .env_clear()
            .env("PATH", self.root.join("bin"))
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("LOG", self.root.join("log"))
            .env("MICMIC_DIST", self.root.join("dist"))
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.root.join("log")).unwrap_or_default()
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn said(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn on_macos_the_package_is_installed_and_a_missing_driver_is_named() {
    for (driver, tag) in [(1, "mac"), (0, "mac-driver")] {
        let m = Machine::new(tag, "Darwin", "arm64");
        m.stub("ls", &format!("exit {driver}"));
        m.release(&["micmic-v9-macos.dmg"]);
        let o = m.install();
        assert!(o.status.success(), "{}", said(&o));
        let log = m.log();
        assert!(
            log.contains("sudo installer -pkg") && log.contains("micmic.pkg -target /"),
            "{log}"
        );
        assert!(log.contains("hdiutil detach"), "{log}");
        assert_eq!(
            said(&o).contains("brew install --cask blackhole-2ch"),
            driver != 0
        );
        assert!(said(&o).contains("type: micmic"));
        assert!(!m.in_home());
    }
}

#[test]
fn on_macos_without_administrator_rights_micmic_goes_to_the_home_folder() {
    for (tag, groups, sudo, forced) in [
        ("no-admin", "staff", 0, false),
        ("sudo-fails", "staff admin", 1, false),
        ("asked", "staff admin", 0, true),
    ] {
        let m = Machine::new(tag, "Darwin", "arm64");
        m.stub("ls", "exit 1");
        m.stub("id", &format!("echo {groups}"));
        m.stub("sudo", &format!(r#"echo "sudo $*" >>"$LOG"; exit {sudo}"#));
        m.release(&["micmic-v9-macos.dmg"]);
        let mut env = vec![("SHELL", "/bin/zsh")];
        if forced {
            env.push(("MICMIC_USER", "1"));
        }
        let o = m.install_with(&env);
        let text = said(&o);
        assert!(o.status.success() && m.in_home(), "{tag}: {text}");
        assert_eq!(m.log().contains("sudo"), tag == "sudo-fails", "{}", m.log());
        // Not on PATH: the line that adds it, and a command that works without it.
        assert!(text.contains(r#"export PATH="$HOME/.local/bin:$PATH""#), "{text}");
        assert!(text.contains(">> ~/.zshrc"), "{text}");
        let full = m.root.join("home/.local/bin/micmic");
        assert!(text.contains(&format!("type: {}", full.display())), "{text}");
        // The driver is the one thing that still needs an administrator.
        assert!(
            text.contains("needs an administrator") && text.contains("Send IT"),
            "{text}"
        );
    }
}

#[test]
fn a_home_folder_already_on_the_path_needs_no_advice() {
    let m = Machine::new("on-path", "Darwin", "arm64");
    m.stub("ls", "exit 0");
    m.release(&["micmic-v9-macos.dmg"]);
    let path = format!(
        "{}:{}",
        m.root.join("bin").display(),
        m.root.join("home/.local/bin").display()
    );
    let o = m.install_with(&[("MICMIC_USER", "1"), ("PATH", &path)]);
    let text = said(&o);
    assert!(o.status.success(), "{text}");
    assert!(
        !text.contains("not on your PATH") && text.contains("type: micmic"),
        "{text}"
    );
}

#[test]
fn on_debian_one_command_brings_micmic_and_pactl() {
    let m = Machine::new("deb", "Linux", "x86_64");
    m.stub("apt-get", "exit 9");
    m.release(&["micmic-v9-linux-x64.deb", "micmic-v9-linux-x64.tar.gz"]);
    let o = m.install();
    assert!(o.status.success(), "{}", said(&o));
    let log = m.log();
    assert!(log.contains("sudo apt-get install -y pulseaudio-utils"), "{log}");
    assert!(log.contains("micmic-v9-linux-x64.deb"), "{log}");
}

#[test]
fn elsewhere_on_linux_the_binary_goes_to_the_home_folder() {
    let m = Machine::new("tar", "Linux", "x86_64");
    let name = "micmic-v9-linux-x64";
    let pack = m.root.join(name);
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(pack.join("micmic"), "#!/bin/sh\necho installed\n").unwrap();
    let tar = Command::new("tar")
        .arg("czf")
        .arg(m.root.join("dist").join(format!("{name}.tar.gz")))
        .arg("-C")
        .arg(&m.root)
        .arg(name)
        .status()
        .unwrap();
    assert!(tar.success());
    m.release(&[&format!("{name}.tar.gz")]);
    let o = m.install();
    assert!(o.status.success(), "{}", said(&o));
    let out = Command::new(m.root.join("home/.local/bin/micmic"))
        .output()
        .unwrap();
    assert_eq!(out.stdout, b"installed\n");
    assert!(said(&o).contains("pactl (pulseaudio-utils"));
    assert_eq!(m.log(), "", "no administrator rights needed");

    // Debian without sudo rights: the same, after saying the system install failed.
    m.stub("apt-get", "exit 9");
    m.stub("sudo", "exit 1");
    m.release(&["micmic-v9-linux-x64.deb", &format!("{name}.tar.gz")]);
    std::fs::remove_file(m.root.join("home/.local/bin/micmic")).unwrap();
    let o = m.install();
    assert!(o.status.success() && m.in_home(), "{}", said(&o));
    assert!(said(&o).contains("system install did not work"));
}

#[test]
fn what_cannot_be_installed_says_why_and_touches_nothing() {
    for (tag, os, arch, why) in [
        ("arm", "Linux", "aarch64", "build from source"),
        ("bsd", "FreeBSD", "x86_64", "use scripts/install.ps1"),
        ("empty", "Darwin", "arm64", "this release has no -macos.dmg file"),
    ] {
        let m = Machine::new(tag, os, arch);
        m.release(&[]);
        let o = m.install();
        assert!(
            !o.status.success() && said(&o).contains(why),
            "{tag}: {}",
            said(&o)
        );
        assert_eq!(m.log(), "");
    }
}
