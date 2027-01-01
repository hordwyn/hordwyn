//! The committed `Cargo.lock` must match the manifests (DEC-987). A release commit that bumps
//! the workspace version has to update every entry naming a workspace crate; otherwise each
//! build rewrites the lock silently and the tagged tree is not the one that was built. A test
//! cannot see this itself (cargo rewrites the lock before it builds the test), so the check
//! runs before any build: first in the lint stage of CI, and in the `cargo xtask` alias.

fn read(path: &str) -> String {
    std::fs::read_to_string(xtask::repo_root().join(path)).unwrap()
}

#[test]
fn ci_refuses_a_lock_file_that_needs_an_update() {
    let ci = read(".gitlab-ci.yml");
    let fmt = ci
        .split("\nclippy:\n")
        .nth(1)
        .expect("a job `clippy` in .gitlab-ci.yml");
    let script: Vec<&str> = fmt
        .lines()
        .take_while(|l| l.is_empty() || l.starts_with(' '))
        .filter_map(|l| l.trim().strip_prefix("- "))
        .collect();
    assert_eq!(
        script.first().copied(),
        Some("cargo metadata --locked --format-version 1 > /dev/null"),
        "the first step of `clippy` (it fetches the crates anyway) checks the lock file: {script:?}"
    );
}

#[test]
fn the_xtask_alias_runs_locked() {
    let config = read("src/rust/.cargo/config.toml");
    assert!(
        config.contains("xtask = \"run --locked --quiet --package xtask --\""),
        "the alias passes --locked so `cargo xtask ci` refuses a stale lock file"
    );
}
