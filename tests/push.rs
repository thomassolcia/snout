//! The hook that checks everything before a push, in a repository created for this and with a pretend check in place of the real one.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(windows)]
const CHECK: (&str, &str) = (
    "check.ps1",
    "Add-Content -LiteralPath ..\\ran.txt 'x'\nexit [int](Test-Path ..\\fail.txt)\n",
);
#[cfg(unix)]
const CHECK: (&str, &str) = (
    "check.sh",
    "echo x >>../ran.txt\n[ ! -e ../fail.txt ] || exit 1\n",
);

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let name = format!("snout-push-{name}-{}", std::process::id());
        let place = Self(std::env::temp_dir().join(name));
        _ = std::fs::remove_dir_all(&place.0);
        std::fs::create_dir_all(place.work().join(".githooks")).unwrap();
        let hook = ".githooks/pre-push";
        // The copy keeps the permission, and without the one to run it Git ignores the hook.
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join(hook);
        std::fs::copy(ours, place.work().join(hook)).unwrap();
        place.write(CHECK.0, CHECK.1);
        place.git(&["init", "-q", "-b", "main"]);
        place.git(&["init", "-q", "--bare", "../there"]);
        place.git(&["remote", "add", "origin", "../there"]);
        place.commit("code.rs");
        place.git(&["push", "-q", "--no-verify", "origin", "main"]);
        place.git(&["config", "core.hooksPath", ".githooks"]);
        place.git(&["switch", "-q", "-c", "work"]);
        place
    }

    fn work(&self) -> PathBuf {
        self.0.join("work")
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.work().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn try_git(&self, args: &[&str]) -> Output {
        let mut git = Command::new("git");
        // This test also runs inside the hook, and none of what Git or the person set up can reach the pretend repository.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                git.env_remove(name);
            }
        }
        let nothing = if cfg!(windows) { "NUL" } else { "/dev/null" };
        git.env("GIT_CONFIG_GLOBAL", nothing)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"])
            .args(args)
            .current_dir(self.work())
            .output()
            .unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self.try_git(args);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "git {args:?}: {said}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// A commit that changes only this file.
    fn commit(&self, name: &str) {
        let more = std::fs::read_to_string(self.work().join(name)).unwrap_or_default();
        self.write(name, &format!("{more}x\n"));
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", name]);
    }

    /// Whether the push went through, how many times the check ran because of it and what was said.
    fn push(&self, args: &[&str]) -> (bool, usize, String) {
        let ran = self.0.join("ran.txt");
        _ = std::fs::remove_file(&ran);
        let out = self.try_git(&[&["push", "-q", "origin"], args].concat());
        let times = std::fs::read_to_string(ran).unwrap_or_default();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), times.lines().count(), said)
    }

    /// What the other side has in this branch.
    fn there(&self, branch: &str) -> Option<String> {
        let all = self.git(&["ls-remote", "origin", &format!("refs/heads/{branch}")]);
        all.split_whitespace().next().map(str::to_owned)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn push_only_goes_through_when_the_check_passes() {
    let place = Place::new("check");
    place.commit("code.rs");
    std::fs::write(place.0.join("fail.txt"), "").unwrap();
    let (passed, times, said) = place.push(&["work"]);
    assert!(!passed && times == 1, "{times} times: {said}");
    assert!(said.contains("Nothing was pushed."), "{said}");
    assert_eq!(place.there("work"), None);

    std::fs::remove_file(place.0.join("fail.txt")).unwrap();
    let (passed, times, said) = place.push(&["work"]);
    assert!(passed && times == 1, "{times} times: {said}");
    assert_eq!(place.there("work"), Some(place.git(&["rev-parse", "HEAD"])));
}

#[test]
fn what_needs_no_check_goes_straight_through() {
    let place = Place::new("straight");
    // A picture in a new branch, and then one more in a branch that is already there.
    for _ in 0..2 {
        place.commit("docs/pt-BR/janela.png");
        let (passed, times, said) = place.push(&["work"]);
        assert!(passed && times == 0, "{times} times: {said}");
    }
    // A picture together with code is code.
    place.commit("docs/window.png");
    place.commit("code.rs");
    assert_eq!(place.push(&["work"]).1, 1);

    // The same files that already passed by hand.
    place.commit("code.rs");
    let tree = place.git(&["rev-parse", "HEAD^{tree}"]);
    place.write(".git/snout-checked", &format!("{tree}\n"));
    let (passed, times, said) = place.push(&["work"]);
    assert!(passed && times == 0, "{times} times: {said}");
    // The note is about those files, not about the next ones.
    place.commit("code.rs");
    assert_eq!(place.push(&["work"]).1, 1);

    let (passed, times, said) = place.push(&["--delete", "work"]);
    assert!(passed && times == 0, "{times} times: {said}");
    assert_eq!(place.there("work"), None);
}

#[test]
fn push_is_refused_when_the_check_would_look_at_other_files() {
    let place = Place::new("other");
    place.commit("code.rs");
    place.write("forgotten.rs", "");
    let (passed, times, said) = place.push(&["work"]);
    assert!(!passed && times == 0, "{times} times: {said}");
    assert!(said.contains("forgotten.rs"), "{said}");

    std::fs::remove_file(place.work().join("forgotten.rs")).unwrap();
    place.git(&["switch", "-q", "main"]);
    let (passed, times, said) = place.push(&["work"]);
    assert!(!passed && times == 0, "{times} times: {said}");
    assert!(said.contains("Switch to the branch"), "{said}");
    assert_eq!(place.there("work"), None);
}
