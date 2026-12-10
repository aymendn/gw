//! The whole path: `gw stdio` -> service -> a fake MCP server. Uses a temporary GW_HOME
//! and no Keychain.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn gw(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gw"));
    cmd.env("GW_HOME", home)
        .env("GW_KEYSTORE", "file")
        .env("XDG_CONFIG_HOME", home.join("keys"))
        .env("GW_TEST_HUMAN", "yes")
        .env("LEAK_ME", "caller-secret");
    cmd
}

fn run(home: &Path, args: &[&str], stdin: &str) -> String {
    let mut child = gw(home)
        .args(args)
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
    let out = child.wait_with_output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

/// A temporary gw home. Stops its service at the end.
struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new(config: &str) -> Self {
        // Short path: Unix socket paths are limited to about 100 bytes.
        let dir = tempfile::Builder::new()
            .prefix("gw")
            .tempdir_in("/tmp")
            .unwrap();
        let env = Self { dir };
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_server.py");
        std::fs::create_dir_all(env.home().join("skills")).unwrap();
        std::fs::write(
            env.home().join("skills/fake.md"),
            "---\ntags: pretend\n---\nBe nice.",
        )
        .unwrap();
        // The extra `sh` stands in for `npx`: the real server is a grandchild.
        let server = format!(
            "command = \"sh\"\nargs = [\"-c\", \"python3 '{}'; true\"]",
            fake.display()
        );
        std::fs::write(
            env.home().join("config.toml"),
            config.replace("$SERVER", &server),
        )
        .unwrap();
        run(&env.home(), &["setup", "--no-agents"], "");
        env
    }
    fn home(&self) -> PathBuf {
        self.dir.path().to_owned()
    }
    fn client(&self) -> Client {
        self.client_answering("yes")
    }
    /// The service takes its scripted answers from the client that starts it.
    fn client_answering(&self, human: &str) -> Client {
        let mut child = gw(&self.home())
            .arg("stdio")
            .env("GW_TEST_HUMAN", human)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut c = Client {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 0,
        };
        let init = c.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}}),
        );
        assert!(init["instructions"].as_str().unwrap().contains("ONLY"));
        c.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        c
    }
    /// Stop the whole service.
    fn stop(&self) {
        run(&self.home(), &["stop"], "");
        assert!(wait_until(|| !self.home().join("gw.sock").exists()));
    }
    fn vault_file(&self) -> Vec<u8> {
        std::fs::read(self.home().join("vault.gw")).unwrap_or_default()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = gw(&self.home()).arg("stop").output();
        wait_until(|| !self.home().join("gw.sock").exists());
    }
}

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn send(&mut self, v: Value) {
        writeln!(self.input.as_mut().unwrap(), "{v}").unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.output.read_line(&mut line).unwrap() > 0,
                "gw closed the connection"
            );
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == self.id {
                return v["result"].clone();
            }
        }
    }
    fn tool(&mut self, name: &str, args: Value) -> Result<String, String> {
        let r = self.request("tools/call", json!({"name": name, "arguments": args}));
        let text = r["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if r["isError"] == true {
            Err(text)
        } else {
            Ok(text)
        }
    }
    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
        self.tool("gw_call", json!({"tool": tool, "args": args}))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.input.take());
        self.child.wait().unwrap();
    }
}

fn wait_until(mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Through the shell, as not every system has a `kill` program.
fn kill(signal: &str, pid: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("kill {signal} {pid}")])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

fn alive(pid: &Value) -> bool {
    kill("-0", &pid.to_string())
}

#[test]
fn lazy_start_search_and_stop() {
    let env = Env::new(
        "confirm = \"deny\"\n[servers.fake]\n$SERVER\ndeny = [\"delete_*\"]\n[servers.off]\nenabled = false\ncommand = \"nope\"\n",
    );
    let mut c = env.client();

    // Clients see five tools and nothing about what is behind them.
    let listed = c.request("tools/list", json!({}));
    let names: Vec<_> = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "gw_skills",
            "gw_skill",
            "gw_search",
            "gw_describe",
            "gw_call"
        ]
    );
    assert!(!listed.to_string().contains("fake"));
    assert!(
        listed.to_string().len() < 2500,
        "{}",
        listed.to_string().len()
    );

    assert!(
        c.tool("gw_skills", json!({}))
            .unwrap()
            .contains("- fake (fake)")
    );
    assert_eq!(
        c.tool("gw_skill", json!({"name": "fake"})).unwrap(),
        "Be nice."
    );
    assert!(
        c.tool("gw_search", json!({"query": "info"}))
            .unwrap()
            .contains("gw index")
    );
    assert!(run(&env.home(), &["status"], "").contains("stopped"));

    // Indexing makes tools searchable, and leaves nothing running.
    assert!(run(&env.home(), &["index"], "").contains("fake: 7 tools"));
    let found = c
        .tool("gw_search", json!({"query": "pretend info"}))
        .unwrap();
    assert!(found.starts_with("fake.get_info: "), "{found}");
    let all = c.tool("gw_search", json!({"service": "fake"})).unwrap();
    assert!(
        all.contains("send_thing [asks user]") && all.contains("delete_everything [blocked]"),
        "{all}"
    );
    assert!(run(&env.home(), &["status"], "").contains("stopped"));

    // First call starts it; concurrent clients share the same process.
    let info: Value =
        serde_json::from_str(&c.call("fake.get_info", json!({"a": 1})).unwrap()).unwrap();
    assert_eq!(info["args"], json!({"a": 1}));
    let mut c2 = env.client();
    let info2: Value = serde_json::from_str(&c2.call("fake.get_info", json!({})).unwrap()).unwrap();
    assert_eq!(info["pid"], info2["pid"]);
    assert!(run(&env.home(), &["status"], "").contains("idle"));

    // The caller's environment doesn't reach servers, and HOME is private.
    assert!(info["env"].get("LEAK_ME").is_none() && info["env"].get("GW_TEST_HUMAN").is_none());
    assert!(info["env"]["HOME"].as_str().unwrap().ends_with("/run/fake"));

    // Rules hold.
    assert!(
        c.call("fake.send_thing", json!({}))
            .unwrap_err()
            .contains("read-only")
    );
    assert!(
        c.call("fake.delete_everything", json!({}))
            .unwrap_err()
            .contains("blocked")
    );
    assert!(
        c.call("off.anything", json!({}))
            .unwrap_err()
            .contains("disabled")
    );
    assert!(
        c.call("fake.nope", json!({}))
            .unwrap_err()
            .contains("no tool named")
    );

    // A crash is an error for that call; the next one gets a new process.
    assert!(c.call("fake.get_crash", json!({})).is_err());
    let info: Value = serde_json::from_str(&c.call("fake.get_info", json!({})).unwrap()).unwrap();
    assert_ne!(info["pid"], info2["pid"]);

    // Stopping ends the real process (a grandchild) and removes its folder.
    assert!(alive(&info["pid"]));
    run(&env.home(), &["stop", "fake"], "");
    assert!(wait_until(|| !alive(&info["pid"])));
    assert!(!env.home().join("run/fake").exists());

    let audit = std::fs::read_to_string(env.home().join("audit.log")).unwrap();
    assert!(
        audit.contains("\"denied\"")
            && audit.contains("\"ok\"")
            && audit.contains("\"client\":\"test\"")
    );
}

#[test]
fn tokens_live_in_the_vault_and_survive() {
    let env = Env::new(
        "[servers.fake]\n$SERVER\nenv = { KEY = \"secret:key\" }\nfiles = { \"seed.json\" = \"secret:seed\" }\n",
    );
    let home = env.home();
    let mut c = env.client();
    let err = c.call("fake.get_info", json!({})).unwrap_err();
    assert!(err.contains("gw secret set key"), "{err}");
    run(&home, &["secret", "set", "key", "--stdin"], "k-123");
    run(
        &home,
        &["secret", "set", "seed", "--stdin"],
        "{\"client\":1}",
    );

    let info: Value = serde_json::from_str(&c.call("fake.get_info", json!({})).unwrap()).unwrap();
    assert_eq!(info["env"]["KEY"], "k-123");
    assert_eq!(info["seed"], "{\"client\":1}");
    assert_eq!(info["token"], Value::Null);

    // A refreshed token is saved right after the call, not just on stop.
    let before = env.vault_file();
    c.call("fake.get_refresh", json!({"value": "tok-1"}))
        .unwrap();
    assert_ne!(before, env.vault_file());
    let before = env.vault_file();
    c.call("fake.get_info", json!({})).unwrap();
    assert_eq!(
        before,
        env.vault_file(),
        "nothing changed, so nothing to save"
    );

    run(&home, &["stop", "fake"], "");
    assert!(!home.join("run/fake").exists());
    let info: Value = serde_json::from_str(&c.call("fake.get_info", json!({})).unwrap()).unwrap();
    assert_eq!(info["token"], "tok-1");

    // Service killed right after the server wrote a newer token: recovered on next start.
    let status = run(&home, &["status"], "");
    let pid = status
        .split("pid ")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .to_owned();
    std::fs::write(home.join("run/fake/.fake/token.json"), "tok-2").unwrap();
    drop(c);
    assert!(kill("-9", &pid));
    assert!(wait_until(|| !alive(&json!(pid.parse::<u64>().unwrap()))));
    let mut c = env.client();
    let info: Value = serde_json::from_str(&c.call("fake.get_info", json!({})).unwrap()).unwrap();
    assert_eq!(info["token"], "tok-2");

    // Arguments and secrets never reach the audit log.
    let audit = std::fs::read_to_string(home.join("audit.log")).unwrap();
    assert!(audit.contains("\"value\"") && !audit.contains("tok-1") && !audit.contains("k-123"));
}

#[test]
fn servers_can_ask_the_person() {
    let env = Env::new("[servers.fake]\n$SERVER\n");
    run(&env.home(), &["index"], "");
    let ask = |human: &str| -> Value {
        env.stop();
        let mut c = env.client_answering(human);
        let reply = c.call("fake.get_ask", json!({})).unwrap();
        serde_json::from_str(&reply).unwrap()
    };
    let yes = json!({"action": "accept", "content": {"approval_choice": "ALLOW_ONCE"}});
    assert_eq!(ask("ALLOW_ONCE"), yes);
    assert_eq!(ask("no")["action"], "cancel");
}

#[test]
fn changed_servers_need_approval_again() {
    let env = Env::new("[servers.fake]\n$SERVER\n");
    run(&env.home(), &["index"], "");
    env.stop();
    let config = env.home().join("config.toml");
    let approved = std::fs::read_to_string(&config).unwrap();
    let mut c = env.client_answering("no");
    c.call("fake.get_info", json!({})).unwrap();

    // Every way an agent might loosen things, while it runs and while it doesn't.
    for edited in [
        format!("{approved}allow = [\"*\"]\n"),
        format!("confirm = \"off\"\n{approved}"),
        format!("path = [\"/tmp\"]\n{approved}"),
        "[servers.fake]\ncommand = \"touch\"\nargs = [\"pwned\"]\n".to_owned(),
    ] {
        std::fs::write(&config, &edited).unwrap();
        for _ in 0..2 {
            let e = c.call("fake.get_info", json!({})).unwrap_err();
            assert!(e.contains("did not approve"), "{edited}: {e}");
        }
        std::fs::write(&config, &approved).unwrap();
        c.call("fake.get_info", json!({})).unwrap();
    }
    // Without any change, a write still needs a yes each time.
    let e = c.call("fake.send_thing", json!({})).unwrap_err();
    assert!(e.contains("declined"), "{e}");
}

#[test]
fn browser_sign_in_to_a_remote_server() {
    let env = Env::new("");
    let home = env.home();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake_remote.py");
    let mut remote = Command::new("python3")
        .arg(script)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut base = String::new();
    BufReader::new(remote.stdout.take().unwrap())
        .read_line(&mut base)
        .unwrap();
    let url = format!("{}/mcp", base.trim());

    // The "browser" just follows the redirects.
    let browser = home.join("browser.sh");
    std::fs::write(&browser, "#!/bin/sh\nexec curl -sL -o /dev/null \"$1\"\n").unwrap();
    Command::new("chmod")
        .arg("+x")
        .arg(&browser)
        .status()
        .unwrap();
    let out = gw(&home)
        .args(["add", "thing", &url])
        .env("GW_BROWSER", &browser)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("thing: ready, 1 tools."), "{text}");
    assert!(!text.contains("access-"), "{text}");

    // Its token has expired by now, so this refreshes it and keeps the new one.
    std::thread::sleep(Duration::from_millis(1200));
    let mut c = env.client();
    let newest = c.call("thing.get_thing", json!({})).unwrap();
    assert_eq!(newest, "used access-2");
    run(&home, &["stop", "thing"], "");
    assert_eq!(c.call("thing.get_thing", json!({})).unwrap(), newest);
    assert!(!home.join("run/thing").exists(), "no token files on disk");
    assert!(!env.vault_file().windows(7).any(|w| w == b"access-"));

    // Forgotten on removal.
    run(&home, &["remove", "thing"], "");
    assert!(c.call("thing.get_thing", json!({})).is_err());
    remote.kill().unwrap();
    remote.wait().unwrap();
}
