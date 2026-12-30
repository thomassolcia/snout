//! The Linux package, actually generated with the test's programs and looked at inside. Installing and removing with apt touches the whole computer, and so it is checked by hand.

#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAMS: [&str; 3] = [
    env!("CARGO_BIN_EXE_snout"),
    env!("CARGO_BIN_EXE_snout-cli"),
    env!("CARGO_BIN_EXE_snout-service"),
];
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Each file of the package and its permission.
const FILES: [(&str, &str); 9] = [
    ("usr/bin/snout", "-rwxr-xr-x"),
    ("usr/bin/snout-cli", "-rwxr-xr-x"),
    ("usr/lib/snout/snout-service", "-rwxr-xr-x"),
    ("usr/lib/systemd/system/snout.service", "-rw-r--r--"),
    (
        "usr/share/applications/io.github.thomassolcia.Snout.desktop",
        "-rw-r--r--",
    ),
    ("usr/share/doc/snout/copyright", "-rw-r--r--"),
    (
        "usr/share/icons/hicolor/512x512/apps/io.github.thomassolcia.Snout.png",
        "-rw-r--r--",
    ),
    (
        "usr/share/icons/hicolor/scalable/apps/io.github.thomassolcia.Snout.svg",
        "-rw-r--r--",
    ),
    (
        "usr/share/polkit-1/actions/io.github.thomassolcia.Snout.policy",
        "-rw-r--r--",
    ),
];

/// A folder that disappears at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("snout-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn run(command: &mut Command) -> String {
    let out = command.output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let error = text(&out.stderr);
    assert!(out.status.success(), "{command:?}\n{error}");
    text(&out.stdout)
}

/// Without the symbols the test programs get ten times smaller, and compressing stops being the slow part.
fn pack(out: &Path) {
    let programs = out.join("programas");
    fs::create_dir(&programs).unwrap();
    for program in PROGRAMS {
        let name = Path::new(program).file_name().unwrap();
        run(Command::new("strip")
            .arg("-o")
            .arg(programs.join(name))
            .arg(program));
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/package.sh");
    run(Command::new("sh").arg(script).arg(programs).arg(out));
}

/// The files of a `tar` listing, with the permission and the owner.
fn listed(text: &str, from: &str) -> BTreeMap<String, (String, String)> {
    let lines = text.lines().filter(|line| line.starts_with('-'));
    let read = |line: &str| {
        let words: Vec<_> = line.split_whitespace().collect();
        let name = words[5].strip_prefix(from)?.to_owned();
        Some((name, (words[0].to_owned(), words[1].to_owned())))
    };
    lines.filter_map(read).collect()
}

fn expected() -> BTreeMap<String, (String, String)> {
    let all = FILES.iter();
    let one = |(name, mode): &(&str, &str)| (name.to_string(), (mode.to_string(), String::new()));
    all.map(one).collect()
}

fn without_owner(
    all: BTreeMap<String, (String, String)>,
    owners: [&str; 2],
) -> BTreeMap<String, (String, String)> {
    let all = all.into_iter();
    all.map(|(name, (mode, owner))| {
        assert!(owners.contains(&owner.as_str()), "{name}: {owner}");
        (name, (mode, String::new()))
    })
    .collect()
}

#[test]
fn packages_put_everything_in_the_right_place() {
    let folder = Folder::new("pacote");
    pack(&folder.0);
    let find = |end: &str| {
        let mut all = fs::read_dir(&folder.0).unwrap();
        all.find_map(|one| {
            let path = one.unwrap().path();
            path.to_str().unwrap().ends_with(end).then_some(path)
        })
        .unwrap()
    };
    let deb = find(".deb");
    let inside = run(Command::new("dpkg-deb").arg("-c").arg(&deb));
    let owners = ["root/root", "0/0"];
    assert_eq!(without_owner(listed(&inside, "./"), owners), expected());

    let field = |name: &str| {
        let mut command = Command::new("dpkg-deb");
        run(command.arg("-f").arg(&deb).arg(name)).trim().to_owned()
    };
    assert_eq!(
        (field("Package"), field("Version")),
        ("snout".into(), VERSION.into())
    );
    let needs = field("Depends");
    for name in ["libc6 (>=", "libfreetype6 (>=", "libxkbcommon0 (>="] {
        assert!(needs.contains(name), "{name} is missing from {needs}");
    }

    let tar = find(".tar.gz");
    let name = tar.file_name().unwrap().to_str().unwrap();
    let top = format!("{}/", name.strip_suffix(".tar.gz").unwrap());
    let inside = run(Command::new("tar").arg("-tvzf").arg(&tar));
    let mut wanted = expected();
    let script = ("-rwxr-xr-x".to_owned(), String::new());
    wanted.insert("install.sh".to_owned(), script);
    let license = ("-rw-r--r--".to_owned(), String::new());
    wanted.insert("LICENSE".to_owned(), license);
    assert_eq!(without_owner(listed(&inside, &top), owners), wanted);

    // The .tar.gz installed in a separate folder, updated and removed.
    run(Command::new("tar")
        .arg("-xzf")
        .arg(&tar)
        .arg("-C")
        .arg(&folder.0));
    let root = folder.0.join("raiz");
    let files = |root: &Path| {
        let out = run(Command::new("find").arg(root).args(["-type", "f"]));
        let from = format!("{}/", root.display());
        let mut all: Vec<_> = out.lines().map(|one| one.replace(&from, "")).collect();
        all.sort();
        all
    };
    let install = |what: &[&str]| {
        let script = folder.0.join(&top).join("install.sh");
        let mut command = Command::new("sh");
        run(command.arg(script).args(what).env("DESTDIR", &root))
    };
    fs::create_dir(&root).unwrap();
    install(&[]);
    install(&[]);
    let all: Vec<_> = expected().into_keys().collect();
    assert_eq!(files(&root), all);
    let other = root.join("usr/share/applications/outro.desktop");
    fs::write(&other, "").unwrap();
    install(&["remove"]);
    assert_eq!(files(&root), ["usr/share/applications/outro.desktop"]);
    assert!(!root.join("usr/lib/snout").exists());
}

#[test]
fn service_and_shortcut_point_to_what_is_installed() {
    let read = |name: &str| {
        let path = format!("{}/assets/linux/{name}", env!("CARGO_MANIFEST_DIR"));
        fs::read_to_string(path).unwrap()
    };
    let value = |text: &str, name: &str| {
        let line = text.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap().split(' ').next().unwrap().to_owned()
    };
    let is_packed = |path: String| FILES.iter().any(|(name, _)| format!("/{name}") == path);
    assert!(is_packed(value(&read("snout.service"), "ExecStart=")));
    let menu = read("io.github.thomassolcia.Snout.desktop");
    for name in ["Exec=", "TryExec="] {
        assert!(is_packed(format!("/usr/bin/{}", value(&menu, name))));
    }
    // The .deb steps are read without being run.
    for name in ["postinst", "prerm", "postrm"] {
        let path = format!("{}/assets/linux/deb/{name}", env!("CARGO_MANIFEST_DIR"));
        run(Command::new("sh").arg("-n").arg(path));
    }
}

/// Without one of these the service starts all the same, and what is missing only shows up later: a folder it doesn't read, or someone who stops finding their own files.
#[test]
fn service_can_do_what_it_needs_and_nothing_more() {
    let unit = include_str!("../assets/linux/snout.service");
    let line = unit
        .lines()
        .find_map(|line| line.strip_prefix("CapabilityBoundingSet="));
    let mut can: Vec<_> = line.unwrap().split(' ').collect();
    can.sort_unstable();
    let needs = [
        "CAP_DAC_READ_SEARCH",
        "CAP_FOWNER",
        "CAP_SETGID",
        "CAP_SETUID",
        "CAP_SYS_ADMIN",
    ];
    assert_eq!(can, needs);
}
