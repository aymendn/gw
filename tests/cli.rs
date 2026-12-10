//! End-to-end tests of the `gw` binary. The keychain is disabled and the passphrase
//! comes from the environment, so these never touch the real Keychain or ~/.gw.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const PASS: &str = "correct horse battery staple";

fn gw(home: &Path, args: &[&str], stdin: Option<&str>, pass: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gw"));
    cmd.args(args)
        .env("GW_HOME", home)
        .env("GW_KEYSTORE", "none")
        .env_remove("GW_PASSPHRASE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(p) = pass {
        cmd.env("GW_PASSPHRASE", p);
    }
    let mut child = cmd.spawn().unwrap();
    {
        let mut input = child.stdin.take().unwrap();
        if let Some(s) = stdin {
            input.write_all(s.as_bytes()).unwrap();
        }
    }
    child.wait_with_output().unwrap()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn err(out: Output) -> String {
    assert!(!out.status.success(), "expected failure");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn secrets_round_trip_and_move_to_another_machine() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("machine-a");
    let b = tmp.path().join("machine-b");

    ok(gw(&a, &["vault", "init"], None, Some(PASS)));
    assert!(err(gw(&a, &["vault", "init"], None, Some(PASS))).contains("already exists"));

    ok(gw(
        &a,
        &["secret", "set", "clickup_token"],
        Some("pk_abc\n"),
        Some(PASS),
    ));
    ok(gw(
        &a,
        &["secret", "set", "apify_token"],
        Some("apify_xyz"),
        Some(PASS),
    ));
    assert_eq!(
        ok(gw(&a, &["secret", "list"], None, Some(PASS))),
        "apify_token\nclickup_token\n"
    );
    assert_eq!(
        ok(gw(
            &a,
            &["secret", "get", "clickup_token"],
            None,
            Some(PASS)
        )),
        "pk_abc"
    );
    assert!(
        err(gw(
            &a,
            &["secret", "get", "clickup_token"],
            None,
            Some("wrong passphrase!")
        ))
        .contains("wrong passphrase")
    );
    assert!(
        err(gw(&a, &["secret", "set", "../bad"], Some("x"), Some(PASS))).contains("secret names")
    );

    // The secret value must not appear in the file in plain text.
    let raw = std::fs::read(a.join("vault.gw")).unwrap();
    assert!(!raw.windows(6).any(|w| w == b"pk_abc"));

    std::fs::create_dir_all(a.join("skills")).unwrap();
    std::fs::write(a.join("skills/gmail.md"), "# Gmail\n").unwrap();
    let bundle = tmp.path().join("gw-bundle.tar");
    ok(gw(
        &a,
        &["vault", "export", bundle.to_str().unwrap()],
        None,
        None,
    ));

    ok(gw(
        &b,
        &["vault", "import", bundle.to_str().unwrap()],
        None,
        None,
    ));
    assert_eq!(
        ok(gw(&b, &["secret", "get", "apify_token"], None, Some(PASS))),
        "apify_xyz"
    );
    assert_eq!(
        std::fs::read_to_string(b.join("skills/gmail.md")).unwrap(),
        "# Gmail\n"
    );

    // Importing over an existing vault needs --force and keeps the old files.
    assert!(
        err(gw(
            &b,
            &["vault", "import", bundle.to_str().unwrap()],
            None,
            None
        ))
        .contains("--force")
    );
    ok(gw(
        &b,
        &["vault", "import", "--force", bundle.to_str().unwrap()],
        None,
        None,
    ));
    let aside = std::fs::read_dir(b.join("backups"))
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| e.file_name().to_string_lossy().starts_with("pre-import-"));
    assert!(aside);

    ok(gw(&b, &["secret", "rm", "apify_token"], None, Some(PASS)));
    assert_eq!(
        ok(gw(&b, &["secret", "list"], None, Some(PASS))),
        "clickup_token\n"
    );
}

#[test]
fn import_rejects_unexpected_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let bundle = tmp.path().join("evil.tar");
    {
        let mut t = tar::Builder::new(std::fs::File::create(&bundle).unwrap());
        let data = b"#!/bin/sh\n";
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        t.append_data(&mut h, "bin/evil.sh", &data[..]).unwrap();
        t.finish().unwrap();
    }
    let home = tmp.path().join("home");
    assert!(
        err(gw(
            &home,
            &["vault", "import", bundle.to_str().unwrap()],
            None,
            None
        ))
        .contains("unexpected entry")
    );
    assert!(!home.join("vault.gw").exists());
}
