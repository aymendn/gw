//! Everything that must come from the person, not from the AI agent: approvals, secret
//! values, and showing the recovery code.
//!
//! On a desktop these are native dialogs, because an agent that runs `gw` controls its
//! terminal but not the screen. Without a desktop, a real terminal is used. With neither,
//! the answer is `Unavailable` and callers refuse.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use age::secrecy::SecretString;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Approved,
    Declined,
    TimedOut,
    /// There is no way to reach a person from here.
    Unavailable,
}

const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq)]
enum Ui {
    Mac,
    Zenity,
    Kdialog,
    Terminal,
    Nobody,
}

fn ui() -> Ui {
    // Over SSH a dialog would open on a screen nobody is looking at.
    let remote = std::env::var_os("SSH_CONNECTION").is_some();
    if cfg!(target_os = "macos") && !remote {
        return Ui::Mac;
    }
    let display = ["WAYLAND_DISPLAY", "DISPLAY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()));
    if cfg!(target_os = "linux") && display && !remote {
        if has("zenity") {
            return Ui::Zenity;
        }
        if has("kdialog") {
            return Ui::Kdialog;
        }
    }
    if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        return Ui::Terminal;
    }
    Ui::Nobody
}

fn has(program: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .any(|d| d.join(program).is_file())
}

/// Scripted answers for the tests. Release builds don't have this: it would let an agent
/// answer for the person.
fn scripted() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("GW_TEST_HUMAN").ok()
    } else {
        None
    }
}

/// One question at a time.
static ASKING: Mutex<()> = Mutex::new(());

/// Yes or no. Anything but a clear yes is a no. Blocking.
pub fn approve(message: &str) -> Answer {
    if let Some(answer) = scripted() {
        return match answer.as_str() {
            "no" => Answer::Declined,
            "nobody" => Answer::Unavailable,
            _ => Answer::Approved,
        };
    }
    let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    match ui() {
        Ui::Mac => {
            // The text is an argument, never spliced into the script.
            const SCRIPT: &str = r#"on run argv
  try
    activate
  end try
  beep
  display dialog (item 1 of argv) with title "gw" buttons {"Deny", "Allow"} default button "Deny" cancel button "Deny" with icon caution giving up after 120
end run"#;
            match run("/usr/bin/osascript", &["-e", SCRIPT, message], None) {
                Some((_, out)) if out.contains("gave up:true") => Answer::TimedOut,
                Some((0, out)) if out.contains("button returned:Allow") => Answer::Approved,
                Some(_) => Answer::Declined,
                None => Answer::TimedOut,
            }
        }
        Ui::Zenity => {
            let args = [
                "--question",
                "--title=gw",
                "--no-markup",
                "--ok-label=Allow",
                "--cancel-label=Deny",
                "--default-cancel",
                "--timeout=120",
                "--width=480",
                "--text",
                message,
            ];
            match run("zenity", &args, None) {
                Some((0, _)) => Answer::Approved,
                Some((1, _)) => Answer::Declined,
                _ => Answer::TimedOut,
            }
        }
        Ui::Kdialog => match run(
            "kdialog",
            &["--title", "gw", "--warningyesno", message],
            None,
        ) {
            Some((0, _)) => Answer::Approved,
            Some(_) => Answer::Declined,
            None => Answer::TimedOut,
        },
        Ui::Terminal => match ask_terminal(&format!("\n{message}\n\nAllow? Type yes: ")) {
            Some(line) if line.trim().eq_ignore_ascii_case("yes") => Answer::Approved,
            _ => Answer::Declined,
        },
        Ui::Nobody => Answer::Unavailable,
    }
}

/// Ask for a secret value with hidden input. `None` if cancelled or nobody is there.
pub fn secret(prompt: &str) -> Option<SecretString> {
    if let Some(answer) = scripted() {
        return answer.strip_prefix("secret:").map(SecretString::from);
    }
    // Someone typing at a terminal expects to be asked right there.
    let terminal = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    let value = match ui() {
        _ if terminal => rpassword::prompt_password(format!("{prompt}: ")).ok(),
        Ui::Mac => {
            const SCRIPT: &str = r#"on run argv
  try
    activate
  end try
  beep
  return text returned of (display dialog (item 1 of argv) with title "gw" default answer "" with hidden answer buttons {"Cancel", "Save"} default button "Save" cancel button "Cancel" giving up after 600)
end run"#;
            ok(run_for(
                "/usr/bin/osascript",
                &["-e", SCRIPT, prompt],
                None,
                Duration::from_secs(610),
            ))
        }
        Ui::Zenity => ok(run_for(
            "zenity",
            &["--entry", "--hide-text", "--title=gw", "--text", prompt],
            None,
            Duration::from_secs(600),
        )),
        Ui::Kdialog => ok(run_for(
            "kdialog",
            &["--title", "gw", "--password", prompt],
            None,
            Duration::from_secs(600),
        )),
        Ui::Terminal | Ui::Nobody => None,
    }?;
    let value = value.trim_matches(['\r', '\n', ' ']).to_owned();
    (!value.is_empty()).then(|| SecretString::from(value))
}

/// Show something secret to the person only. Returns whether they said they saved it.
pub fn show_code(message: &str, code: &str) -> bool {
    if let Some(answer) = scripted() {
        // Tests need to read it; release builds never get here.
        if let Some(path) = answer.strip_prefix("code:") {
            let _ = std::fs::write(path, code);
        }
        return true;
    }
    let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    // Passed on stdin, since arguments are visible to other programs.
    match ui() {
        Ui::Mac => {
            let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                r#"try
  activate
end try
beep
set theCode to "{code}"
repeat
  set answer to display dialog "{message}" & return & return & theCode with title "gw" buttons {{"Later", "Copy", "I saved it"}} default button "Copy" cancel button "Later"
  if button returned of answer is "Copy" then
    set the clipboard to theCode
  else
    return "saved"
  end if
end repeat"#,
                code = quote(code),
                message = quote(message),
            );
            let out = run_for(
                "/usr/bin/osascript",
                &["-"],
                Some(&script),
                Duration::from_secs(600),
            );
            ok(out).is_some_and(|o| o.trim() == "saved")
        }
        Ui::Zenity => {
            let args = [
                "--text-info",
                "--title=gw",
                "--width=560",
                "--height=240",
                "--ok-label=I saved it",
                "--cancel-label=Later",
            ];
            let text = format!("{message}\n\n{code}\n");
            let out = run_for("zenity", &args, Some(&text), Duration::from_secs(600));
            ok(out).is_some()
        }
        // kdialog can't take text on stdin, so use the terminal if there is one.
        Ui::Kdialog | Ui::Terminal if std::io::stderr().is_terminal() => {
            let shown = format!("\n{message}\n\n    {code}\n\nType saved once you have: ");
            ask_terminal(&shown).is_some_and(|l| l.trim().eq_ignore_ascii_case("saved"))
        }
        _ => false,
    }
}

/// Pick one of `options`. `None` if cancelled or nobody is there.
pub fn choose(message: &str, options: &[String]) -> Option<usize> {
    if let Some(answer) = scripted() {
        return options.iter().position(|o| *o == answer);
    }
    let _one = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    let labels: Vec<&str> = options.iter().map(String::as_str).collect();
    let picked = match ui() {
        Ui::Mac => {
            const SCRIPT: &str = r#"on run argv
  try
    activate
  end try
  beep
  set picked to choose from list (rest of argv) with title "gw" with prompt (item 1 of argv)
  if picked is false then error number -128
  return item 1 of picked
end run"#;
            let mut args = vec!["-e", SCRIPT, message];
            args.extend(labels);
            ok(run("/usr/bin/osascript", &args, None))?
        }
        Ui::Zenity => {
            let mut args = vec![
                "--list",
                "--title=gw",
                "--text",
                message,
                "--column=",
                "--hide-header",
            ];
            args.extend(labels);
            ok(run("zenity", &args, None))?
        }
        _ => return None,
    };
    options.iter().position(|o| o == picked.trim())
}

/// Open a web page in the person's browser.
pub fn open_browser(url: &str) -> bool {
    let program = match std::env::var("GW_BROWSER") {
        Ok(p) if cfg!(debug_assertions) => p,
        _ if cfg!(target_os = "macos") => "/usr/bin/open".into(),
        _ => "xdg-open".into(),
    };
    Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn ok(result: Option<(i32, String)>) -> Option<String> {
    result.filter(|(code, _)| *code == 0).map(|(_, out)| out)
}

fn run(program: &str, args: &[&str], input: Option<&str>) -> Option<(i32, String)> {
    run_for(program, args, input, TIMEOUT + Duration::from_secs(5))
}

/// Exit code and output, or `None` if it didn't start or took too long.
fn run_for(
    program: &str,
    args: &[&str],
    input: Option<&str>,
    limit: Duration,
) -> Option<(i32, String)> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(text.as_bytes()).ok()?;
    }
    let began = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if began.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some((status.code().unwrap_or(-1), out))
}

fn ask_terminal(prompt: &str) -> Option<String> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    tty.write_all(prompt.as_bytes()).ok()?;
    let mut line = String::new();
    BufReader::new(tty).read_line(&mut line).ok()?;
    Some(line)
}
