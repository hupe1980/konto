//! What ships and how: base images and actions pinned, no root, the demo on this machine only.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[expect(clippy::disallowed_methods, reason = "the test reads the repository")]
fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap()
}

fn pinned(image: &str) -> bool {
    image
        .split_once("@sha256:")
        .is_some_and(|(_, digest)| digest.len() == 64)
}

#[test]
fn the_image_is_built_from_pinned_bases_and_runs_without_root() {
    let text = read("Dockerfile");
    let mut stages: Vec<&str> = Vec::new();
    for line in text.lines().filter_map(|l| l.strip_prefix("FROM ")) {
        let (base, name) = line.split_once(" AS ").unwrap();
        assert!(stages.contains(&base) || pinned(base), "{base}");
        stages.push(name);
    }
    assert_eq!(stages.last(), Some(&"kontod"), "the default target");
    let last = text.rsplit("\nFROM ").next().unwrap();
    assert!(last.contains("USER nonroot:nonroot") && last.contains(r#""healthcheck"]"#));
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|l| l.strip_prefix("channel"))
        .unwrap()
        .trim_matches([' ', '=', '"']);
    assert!(
        text.contains(&format!("FROM rust:{channel}-")),
        "the image builds with the toolchain the tests run on"
    );
}

#[test]
fn the_demo_is_reachable_from_this_machine_only() {
    let text = read("deploy/demo/compose.yaml");
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut ports = 0;
    for (i, line) in lines.iter().enumerate() {
        if *line == "ports:" {
            for port in lines[i + 1..].iter().take_while(|l| l.starts_with("- ")) {
                assert!(port.starts_with(r#"- "127.0.0.1:"#), "{port}");
                ports += 1;
            }
        }
        if let Some(image) = line.strip_prefix("image: ") {
            assert!(pinned(image) || image.starts_with("konto-demo/"), "{image}");
        }
    }
    assert_eq!(ports, 1);
}

#[test]
fn every_action_and_service_is_pinned() {
    let mut seen = 0;
    for entry in std::fs::read_dir(root().join(".github/workflows")).unwrap() {
        let name = entry.unwrap().file_name();
        let text = read(&format!(".github/workflows/{}", name.to_str().unwrap()));
        for line in text.lines() {
            if let Some(image) = line.trim().strip_prefix("image: ") {
                assert!(pinned(image), "{image}");
            }
            let Some((_, action)) = line.split_once("uses: ") else {
                continue;
            };
            let commit = action.split_once('@').unwrap().1;
            let commit = commit.split(' ').next().unwrap();
            assert!(
                commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
                "{action}"
            );
            seen += 1;
        }
    }
    assert!(seen > 20, "{seen}");
}

#[test]
fn a_release_is_published_only_with_its_attested_image() {
    let text = read(".github/workflows/release.yml");
    for needed in [
        "uses: actions/attest-build-provenance@",
        "sbom: true",
        "provenance: mode=max",
    ] {
        assert!(text.contains(needed), "{needed}");
    }
    let publish = text.split("\n  publish:").nth(1).unwrap();
    let needs = publish.lines().find(|l| l.contains("needs:")).unwrap();
    assert!(needs.contains("attest"), "{needs}");
}
