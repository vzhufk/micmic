//! The packaging and install scripts must agree with each other; only a release
//! would show it otherwise.

fn read(file: &str) -> String {
    let path = format!("{}/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    // A Windows checkout may end lines with CRLF.
    text.replace("\r\n", "\n")
}

#[test]
fn install_scripts_ask_for_files_that_are_built() {
    let package = read("scripts/package.sh");
    let (sh, ps1) = (read("scripts/install.sh"), read("scripts/install.ps1"));
    for (built, script, wanted) in [
        ("micmic-v$version-macos", &sh, "-macos.dmg"),
        ("micmic-v$version-linux-x64", &sh, "-linux-x64.deb"),
        ("micmic-v$version-linux-x64", &sh, "-linux-x64.tar.gz"),
        ("micmic-v$version-windows-x64", &ps1, "-windows-x64"),
    ] {
        assert!(package.contains(built), "package.sh builds {built}");
        assert!(script.contains(wanted), "install script asks for {wanted}");
    }
    // The .dmg holds the .pkg the script installs.
    assert!(package.contains("/micmic.pkg") && sh.contains("/micmic.pkg"));
}

#[test]
fn the_vb_cable_package_is_one_and_the_same_everywhere() {
    let package = read("scripts/package.sh");
    let ps1 = read("scripts/install.ps1");
    let zip = "VBCABLE_Driver_Pack46.zip";
    for file in [
        &package,
        &ps1,
        &read("scripts/micmic.wxs"),
        &read("src/win_mic.rs"),
    ] {
        assert!(file.contains(zip), "{zip}");
    }
    let sum = package
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|w| w.len() == 64)
        .expect("package.sh pins a SHA-256");
    assert!(ps1.contains(sum), "install.ps1 pins the same SHA-256");
    // VB-Audio's condition for shipping it.
    assert!(ps1.contains("www.vb-cable.com") && ps1.contains("donationware"));
}

/// VB-Cable's unused 16-channel device is disabled by the install itself, however
/// micmic was installed. It is the only device any platform can hide.
#[test]
fn both_windows_installs_hide_the_unused_device() {
    assert!(read("scripts/micmic.wxs").contains(r#"ExeCommand="virtual-mic""#));
    assert!(read("scripts/install.ps1").contains("& $exe virtual-mic"));
}

#[test]
fn the_windows_installer_takes_only_files_that_are_staged() {
    let package = read("scripts/package.sh");
    let wxs = read("scripts/micmic.wxs");
    let staged = package.lines().find(|l| l.starts_with("docs=(")).unwrap();
    for part in wxs.split("$(Source)\\").skip(1) {
        let file = part.split('"').next().unwrap();
        assert!(
            staged.contains(file) || file == "micmic.exe" || file.starts_with("VBCABLE"),
            "{file} is in micmic.wxs but not staged"
        );
    }
    // Where the installer puts micmic is where the script looks for it.
    assert!(wxs.contains(r#"Name="Programs""#));
    assert!(read("scripts/install.ps1").contains(r"Programs\micmic\micmic.exe"));
}

#[test]
fn the_docs_point_at_scripts_that_exist() {
    let docs = read("docs/cli.md");
    for script in ["scripts/install.sh", "scripts/install.ps1"] {
        assert!(docs.contains(script), "{script}");
        read(script);
    }
}

/// The .msi and the script make the same Start menu entry: micmic in a terminal that
/// stays open.
#[test]
fn both_windows_installs_add_a_start_menu_shortcut() {
    let wxs = read("scripts/micmic.wxs");
    assert!(wxs.contains(r#"Directory="ProgramMenuFolder" Name="micmic""#));
    assert!(wxs.contains(r#"Arguments="/k &quot;&quot;[INSTALLFOLDER]micmic.exe&quot;&quot;""#));
    let ps1 = read("scripts/install.ps1");
    assert!(ps1.contains("'micmic.lnk'") && ps1.contains(r#"$open = "/k `"`"$exe`"`"""#));
}

/// The install script sends people to a section of the command line docs.
#[test]
fn the_paragraph_for_it_is_where_the_script_says() {
    assert!(read("scripts/install.sh").contains("#asking-it-for-the-mac-audio-driver"));
    assert!(read("docs/cli.md").contains("\n#### Asking IT for the Mac audio driver\n"));
}

/// The desktop app's files sit in the same release: the install scripts must not take
/// one for the command line's.
#[test]
fn the_app_files_are_named_apart() {
    let app = read("scripts/app-artifacts.sh");
    assert!(app.contains(r#"name="micmic-desktop-v$version""#));
    assert!(read("scripts/install.sh").contains(r#"grep -v "micmic-desktop-""#));
    assert!(read("scripts/install.ps1").contains("-notmatch 'micmic-desktop-'"));
    let version = format!("\"version\": \"{}\"", env!("CARGO_PKG_VERSION"));
    assert!(read("app/tauri.conf.json").contains(&version));
    let manifest = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
    assert!(read("app/Cargo.toml").contains(&manifest));
}

/// The checksum is checked before anything is mounted or installed.
#[cfg(any(target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
#[test]
fn a_download_with_a_wrong_checksum_is_not_installed() {
    let dir = std::env::temp_dir().join(format!("micmic-bad-sum-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut sums = String::new();
    for suffix in ["-macos.dmg", "-linux-x64.deb", "-linux-x64.tar.gz"] {
        std::fs::write(dir.join(format!("micmic-v0{suffix}")), "not the package").unwrap();
        sums += &format!("{}  micmic-v0{suffix}\n", "0".repeat(64));
    }
    std::fs::write(dir.join("SHA256SUMS"), sums).unwrap();
    let out = std::process::Command::new("sh")
        .arg(format!("{}/scripts/install.sh", env!("CARGO_MANIFEST_DIR")))
        .env("MICMIC_DIST", &dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("does not match"), "{err}");
}

/// The Windows script stops at the checksum, before the installer runs.
#[cfg(windows)]
#[test]
fn a_windows_download_with_a_wrong_checksum_is_not_installed() {
    let dir = std::env::temp_dir().join(format!("micmic-bad-msi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("micmic-v0-windows-x64.msi"), "not the package").unwrap();
    let sums = format!("{}  micmic-v0-windows-x64.msi\n", "0".repeat(64));
    std::fs::write(dir.join("SHA256SUMS"), sums).unwrap();
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(format!("{}/scripts/install.ps1", env!("CARGO_MANIFEST_DIR")))
        .env("MICMIC_DIST", &dir)
        .env("MICMIC_SKIP_DRIVER", "1")
        // A PowerShell 7 parent leaves a module path Windows PowerShell cannot use.
        .env_remove("PSModulePath")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("does not match"), "{err}");
}
