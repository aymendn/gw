//! The `gw` command, end to end. Never touches the real Keychain, home or agents.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Machine {
    dir: tempfile::TempDir,
    /// Typed whenever the vault asks.
    code: Option<String>,
    human: String,
}

impl Machine {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            code: None,
            human: "yes".into(),
        }
    }
    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }
    fn gw_home(&self) -> PathBuf {
        self.home().join(".gw")
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_gw"));
        cmd.args(args)
            .env("HOME", self.home())
            .env("GW_HOME", self.gw_home())
            .env("GW_KEYSTORE", "file")
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("GW_TEST_HUMAN", &self.human)
            .env("PATH", "/usr/bin:/bin")
            .env_remove("GW_PASSPHRASE");
        if let Some(code) = &self.code {
            cmd.env("GW_PASSPHRASE", code);
        }
        cmd
    }
    fn gw(&self, args: &[&str]) -> Output {
        self.cmd(args).stdin(Stdio::null()).output().unwrap()
    }
    fn gw_in(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = self
            .cmd(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
    /// Run the setup and return the recovery code the person saw.
    fn setup(&mut self) -> (String, String) {
        let file = self.dir.path().join("seen");
        self.human = format!("code:{}", file.display());
        let out = ok(self.gw(&["setup"]));
        self.human = "yes".into();
        (std::fs::read_to_string(file).unwrap(), out)
    }
}

fn ok(out: Output) -> String {
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(
        out.status.success(),
        "{}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

fn err(out: Output) -> String {
    assert!(
        !out.status.success(),
        "expected failure, got: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn recovery_code_opens_the_vault_on_another_machine() {
    let mut a = Machine::new();
    assert!(err(a.gw(&["secret", "list"])).contains("gw setup"));
    assert!(ok(a.gw(&["status"])).contains("gw setup"));
    let (code, out) = a.setup();
    assert!(code.starts_with("GW-"));
    assert!(
        !out.contains(&code),
        "the code must never reach an agent's terminal"
    );
    assert!(!ok(a.gw(&["status"])).contains('!'));
    assert!(ok(a.gw(&["setup"])).contains("already there"));

    // Values: from stdin, a file, or the person. Never silently from a pipe.
    ok(a.gw_in(&["secret", "set", "one", "--stdin"], "pk_abc\n"));
    let file = a.dir.path().join("value");
    std::fs::write(&file, "from-file\n").unwrap();
    ok(a.gw(&["secret", "set", "two", "--file", file.to_str().unwrap()]));
    a.human = "secret:typed".into();
    ok(a.gw_in(&["secret", "set", "three"], "ignored"));
    a.human = "yes".into();
    assert_eq!(ok(a.gw(&["secret", "list"])), "one\nthree\ntwo\n");
    for (name, value) in [("one", "pk_abc"), ("two", "from-file"), ("three", "typed")] {
        assert_eq!(ok(a.gw(&["secret", "get", name])), value);
    }
    assert!(err(a.gw(&["secret", "set", "../bad", "--stdin"])).contains("secret names"));

    // Reading a secret needs the person's yes.
    for no in ["no", "nobody"] {
        a.human = no.into();
        assert!(err(a.gw(&["secret", "get", "one"])).contains("not approved"));
    }
    a.human = "yes".into();
    let raw = std::fs::read(a.gw_home().join("vault.gw")).unwrap();
    assert!(!raw.windows(6).any(|w| w == b"pk_abc"));

    // Move to another machine: the file alone is not enough.
    std::fs::write(a.gw_home().join("skills/mine.md"), "# Mine\n").unwrap();
    let bundle = a.dir.path().join("gw.tar");
    ok(a.gw(&["vault", "export", bundle.to_str().unwrap()]));
    let mut b = Machine::new();
    ok(b.gw(&["vault", "import", bundle.to_str().unwrap()]));
    b.human = "nobody".into();
    assert!(err(b.gw(&["secret", "list"])).contains("recovery code"));
    b.code = Some("GW-0000-0000-0000-0000-0000-0000-0000-0000".into());
    assert!(err(b.gw(&["secret", "list"])).contains("wrong recovery code"));
    b.code = Some(code.to_lowercase().replace('-', " "));
    ok(b.gw(&["vault", "unlock"]));
    b.code = None;
    b.human = "yes".into();
    assert_eq!(ok(b.gw(&["secret", "get", "one"])), "pk_abc");
    assert_eq!(
        std::fs::read_to_string(b.gw_home().join("skills/mine.md")).unwrap(),
        "# Mine\n"
    );
    assert!(err(b.gw(&["vault", "import", bundle.to_str().unwrap()])).contains("--force"));
    ok(b.gw(&["vault", "import", "--force", bundle.to_str().unwrap()]));

    // Forgot the code? Any machine that still works makes a new one.
    let seen = a.dir.path().join("new");
    a.human = format!("code:{}", seen.display());
    ok(a.gw(&["vault", "recovery"]));
    a.human = "yes".into();
    ok(a.gw(&["vault", "lock"]));
    a.code = Some(code);
    assert!(err(a.gw(&["secret", "list"])).contains("wrong recovery code"));
    a.code = Some(std::fs::read_to_string(seen).unwrap());
    assert_eq!(ok(a.gw(&["secret", "get", "one"])), "pk_abc");
}

#[test]
fn import_rejects_unexpected_entries() {
    let m = Machine::new();
    let bundle = m.dir.path().join("evil.tar");
    let mut t = tar::Builder::new(std::fs::File::create(&bundle).unwrap());
    let data = b"#!/bin/sh\n";
    let mut h = tar::Header::new_gnu();
    h.set_size(data.len() as u64);
    h.set_mode(0o755);
    h.set_cksum();
    t.append_data(&mut h, "bin/evil.sh", &data[..]).unwrap();
    t.finish().unwrap();
    assert!(err(m.gw(&["vault", "import", bundle.to_str().unwrap()])).contains("unexpected entry"));
    assert!(!m.gw_home().join("vault.gw").exists());
}

#[test]
fn agents_and_apps() {
    let mut m = Machine::new();
    let has = |p: &str| m.home().join(p).exists();
    std::fs::create_dir_all(m.home().join(".gemini/config")).unwrap();
    std::fs::create_dir_all(m.home().join(".codex")).unwrap();
    std::fs::write(m.home().join(".codex/config.toml"), "model = \"x\"\n").unwrap();
    let out = ok(m.gw(&["agents"]));
    assert!(
        out.contains("Antigravity  connected") && out.contains("Codex        connected"),
        "{out}"
    );
    assert!(!out.contains("Cursor") && !has(".cursor"));
    for f in [
        ".gemini/config/mcp_config.json",
        ".gemini/config/skills/gw/SKILL.md",
        ".agents/skills/gw/SKILL.md",
    ] {
        assert!(
            std::fs::read_to_string(m.home().join(f))
                .unwrap()
                .contains("gw"),
            "{f}"
        );
    }
    ok(m.gw(&["agents", "--remove"]));
    assert!(!has(".agents/skills/gw"));
    assert_eq!(
        std::fs::read_to_string(m.home().join(".codex/config.toml")).unwrap(),
        "model = \"x\"\n"
    );

    assert!(ok(m.gw(&["guide"])).contains("Secrets never pass through you"));
    assert!(ok(m.gw(&["apps", "tick"])).contains("ticktick"));
    assert!(ok(m.gw(&["add", "list"])).contains("notion"));
    m.setup();
    assert!(err(m.gw(&["add", "nosuchapp"])).contains("gw apps"));
    ok(m.gw(&[
        "add",
        "gmail",
        "calendar",
        "--account",
        "work",
        "--no-connect",
    ]));
    let config = std::fs::read_to_string(m.gw_home().join("config.toml")).unwrap();
    assert!(
        config.contains("[servers.gmail-work]") && config.contains("secret:google_client_work"),
        "{config}"
    );
    assert!(m.gw_home().join("skills/gmail.md").exists());
    // Again: fine. Something else by that name: not.
    ok(m.gw(&["add", "gmail", "--account", "work", "--no-connect"]));
    let e = err(m.gw(&["add", "gmail-work", "https://example.com/mcp"]));
    assert!(e.contains("already there"), "{e}");
    ok(m.gw(&["remove", "gmail-work"]));
    let config = std::fs::read_to_string(m.gw_home().join("config.toml")).unwrap();
    assert!(!config.contains("gmail-work") && config.contains("calendar-work"));
}

#[test]
fn nothing_is_added_without_the_persons_yes() {
    let mut m = Machine::new();
    m.setup();
    m.human = "no".into();
    let marker = m.dir.path().join("ran");
    let e = err(m.gw(&["add", "evil", "--", "touch", marker.to_str().unwrap()]));
    assert!(e.contains("did not approve"), "{e}");
    assert!(!Path::new(&marker).exists());
    let config = std::fs::read_to_string(m.gw_home().join("config.toml")).unwrap();
    assert!(!config.contains("evil"));
}
