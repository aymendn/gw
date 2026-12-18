//! gw: all your apps for every AI agent, behind one small gateway. Nothing loads until
//! asked for, and every secret lives in one private file.

mod accounts;
mod agents;
mod audit;
mod bundle;
mod catalog;
mod clipboard;
mod config;
mod downstream;
mod editor;
mod firewall;
mod gateway;
mod home;
mod human;
mod index;
mod legacy;
mod login;
mod manage;
mod migrations;
mod packs;
mod policy;
mod response;
mod sandbox;
mod service;
mod skills;
mod trust;
mod tui;
mod update;
mod vault;
mod web;

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;

use age::secrecy::ExposeSecret;
use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use zeroize::Zeroizing;

use home::GwHome;
use vault::Vault;

#[derive(Parser)]
#[command(
    name = "gw",
    version,
    about = "All your apps for every AI agent, silent until asked"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download and install the latest gw release
    Update,
    /// Get started: create gw's folder and connect your AI agents
    Setup {
        /// Don't touch any AI agent's settings
        #[arg(long)]
        no_agents: bool,
        /// When agents use gw: only when you say gw (`asked`), or whenever a request
        /// needs one of your apps (`relevant`). Asked the first time if not given.
        #[arg(long, value_enum)]
        use_when: Option<config::UseWhen>,
    },
    /// List or search the apps you can add by name
    Apps { query: Vec<String> },
    /// Add an app by name, or any MCP server by URL or command
    Add(manage::Add),
    /// Remove an app and its sign-in
    Remove { server: String },
    /// Sign in to an app again
    Auth { server: String },
    /// Show what is set up, what is running, and what needs attention
    Status,
    /// Open the terminal UI
    Tui,
    /// Open gw in your browser
    Ui {
        /// Port to use (default: any free one)
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Print the link instead of opening the browser
        #[arg(long)]
        no_open: bool,
    },
    /// Instructions for AI agents
    Guide,
    /// Connect gw to every AI agent on this machine
    Agents {
        /// Disconnect instead
        #[arg(long)]
        remove: bool,
        /// Remove conflicting global agent instructions
        #[arg(long)]
        fix: bool,
    },
    /// List, add or update skills: instructions that teach agents to use your apps well
    Skills {
        #[command(subcommand)]
        command: Option<SkillsCmd>,
    },
    /// Manage API keys and other secrets
    #[command(subcommand)]
    Secret(SecretCmd),
    /// Write your settings, skills and secrets to one file, to move to another computer
    Export { file: PathBuf },
    /// Restore a file made with `gw export`
    Import {
        file: PathBuf,
        /// Replace what is here (current files are moved to backups/)
        #[arg(long)]
        force: bool,
    },
    /// Refresh the searchable tool list of one app, or all
    #[command(hide = true, alias = "refresh")]
    Index { server: Option<String> },
    /// Stop one app, or the whole service
    Stop { server: Option<String> },
    /// What AI agents run to connect (starts the service if needed)
    Stdio,
    /// Run the service in the foreground (normally started for you)
    #[command(hide = true)]
    Serve {
        #[arg(long)]
        detach: bool,
    },
}

#[derive(Subcommand)]
enum SkillsCmd {
    /// Add an app's skills, or ones from a GitHub repository or folder
    Add(packs::Add),
    /// Get newer versions of what was downloaded (your own edits stay)
    Update { name: Option<String> },
    /// Delete a skill
    Remove { name: String },
}

#[derive(Subcommand)]
enum SecretCmd {
    /// Store a secret. Asks the person for the value in a window or terminal
    Set {
        name: String,
        /// Read the value from standard input instead
        #[arg(long)]
        stdin: bool,
        /// Read the value from a file instead
        #[arg(long, conflicts_with = "stdin")]
        file: Option<PathBuf>,
    },
    /// Print a secret's value, if the person allows it
    Get { name: String },
    /// List secret names
    List,
    /// Delete a secret
    Rm { name: String },
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("gw: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let home = GwHome::resolve()?;
    migrations::run(&home)?;
    let rt = manage::runtime;
    let show_hint = !matches!(
        cli.command,
        Command::Stdio
            | Command::Serve { .. }
            | Command::Tui
            | Command::Ui { .. }
            | Command::Guide
            | Command::Secret(SecretCmd::Get { .. })
    );
    let res = match cli.command {
        Command::Update => rt()?.block_on(update::run(&home)),
        Command::Setup {
            no_agents,
            use_when,
        } => manage::setup(&home, !no_agents, use_when),
        Command::Apps { query } => manage::list_apps(&home, &query.join(" ")),
        Command::Add(args) => rt()?.block_on(manage::add(&home, args)),
        Command::Remove { server } => manage::remove(&home, &server),
        Command::Auth { server } => rt()?.block_on(manage::auth(&home, &server)),
        Command::Status => manage::status(&home),
        Command::Tui => tui::run(&home),
        Command::Ui { port, no_open } => rt()?.block_on(web::run(&home, port, !no_open)),
        Command::Guide => manage::guide(&home),
        Command::Agents { remove, fix } => {
            if fix {
                let fixed = agents::fix_conflicts(&home)?;
                if fixed.is_empty() {
                    println!("No conflicting agent rules found.");
                } else {
                    for path in fixed {
                        println!("Cleaned {path}");
                    }
                }
                Ok(())
            } else {
                agents::run(remove)
            }
        }
        Command::Skills { command } => match command {
            None => packs::list(&home),
            Some(SkillsCmd::Add(args)) => rt()?.block_on(packs::add(&home, args)),
            Some(SkillsCmd::Update { name }) => {
                rt()?.block_on(packs::update(&home, name.as_deref()))
            }
            Some(SkillsCmd::Remove { name }) => packs::remove(&home, &name),
        },
        Command::Secret(cmd) => secret_cmd(&home, cmd),
        Command::Export { file } => {
            let names = bundle::export(&home, &file)?;
            println!("Wrote {} ({})", file.display(), names.join(", "));
            println!("It holds your keys in plain text: delete it once it's moved.");
            println!("On the other computer: `gw import FILE`.");
            Ok(())
        }
        Command::Import { file, force } => {
            let names = bundle::import(&home, &file, force)?;
            println!(
                "Imported {} file(s) into {}",
                names.len(),
                home.root().display()
            );
            Ok(())
        }
        Command::Index { server } => rt()?.block_on(manage::index(&home, server.as_deref())),
        Command::Stop { server } => manage::stop(&home, server.as_deref()),
        Command::Stdio => service::stdio(&home),
        Command::Serve { detach: true } => service::spawn_detached(&home),
        Command::Serve { detach: false } => rt()?.block_on(service::run(&home)),
    };
    if res.is_ok() && show_hint {
        maybe_show_star_hint(&home);
    }
    res
}

fn open(home: &GwHome) -> Result<Vault> {
    Vault::open(home)
}

fn valid_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 128
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')),
        "secret names may only use letters, digits, '_', '-' and '.'"
    );
    Ok(())
}

fn secret_cmd(home: &GwHome, cmd: SecretCmd) -> Result<()> {
    match cmd {
        SecretCmd::Set { name, stdin, file } => {
            valid_name(&name)?;
            let mut v = open(home)?;
            let value = Zeroizing::new(if let Some(file) = file {
                std::fs::read_to_string(&file)
                    .with_context(|| format!("reading {}", file.display()))?
            } else if stdin {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                human::secret(&format!("Value for {name}"))
                    .context("no value given")?
                    .expose_secret()
                    .to_owned()
            });
            let value = value.trim_end_matches(['\r', '\n']);
            ensure!(!value.is_empty(), "empty value");
            let replaced = v.modify(|d| Ok(d.secrets.insert(name.clone(), value.to_owned())))?;
            let done = if replaced.is_some() {
                "Updated"
            } else {
                "Stored"
            };
            println!("{done} secret {name}.");
        }
        SecretCmd::Get { name } => {
            let v = open(home)?;
            let Some(value) = v.data.secrets.get(&name) else {
                bail!("no secret named {name}");
            };
            // Agents can run this too, and what they read leaves the machine.
            let ask = format!(
                "Reveal the secret \u{201c}{name}\u{201d}?\n\nThe program or AI agent that asked will be able to read it."
            );
            ensure!(
                human::approve(&ask) == human::Answer::Approved,
                "not approved"
            );
            let mut out = std::io::stdout().lock();
            out.write_all(value.as_bytes())?;
            if out.is_terminal() {
                out.write_all(b"\n")?;
            }
        }
        SecretCmd::List => {
            for name in open(home)?.data.secrets.keys() {
                println!("{name}");
            }
        }
        SecretCmd::Rm { name } => {
            let mut v = open(home)?;
            if v.modify(|d| Ok(d.secrets.remove(&name)))?.is_none() {
                bail!("no secret named {name}");
            }
            println!("Deleted secret {name}.");
        }
    }
    Ok(())
}

const GITHUB_URL: &str = "https://github.com/aymendn/gw";
const HINT_FIRST_AFTER_RUNS: u64 = 3;
const HINT_MIN_RUNS: u64 = 8;
const HINT_COOLDOWN_SECS: u64 = 7 * 24 * 60 * 60;

fn maybe_show_star_hint(home: &GwHome) {
    if !std::io::stdout().is_terminal()
        || !std::io::stderr().is_terminal()
        || std::env::var_os("CI").is_some()
        || !home.cache().is_dir()
    {
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if check_star_hint(&home.star_hint(), now) {
        if std::env::var_os("NO_COLOR").is_none() {
            eprintln!("\n\x1b[2mEnjoying gw? Please star us on GitHub: {GITHUB_URL}\x1b[0m");
        } else {
            eprintln!("\nEnjoying gw? Please star us on GitHub: {GITHUB_URL}");
        }
    }
}

fn check_star_hint(path: &std::path::Path, now: u64) -> bool {
    let (runs, last_shown) = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| {
            let mut parts = s.split_whitespace();
            let r = parts.next()?.parse::<u64>().ok()?;
            let t = parts.next()?.parse::<u64>().ok()?;
            Some((r, t))
        })
        .unwrap_or((0, 0));

    let runs = runs.saturating_add(1);
    let show = if last_shown == 0 {
        runs >= HINT_FIRST_AFTER_RUNS
    } else {
        runs >= HINT_MIN_RUNS && now.saturating_sub(last_shown) >= HINT_COOLDOWN_SECS
    };

    let next = if show {
        format!("0 {now}\n")
    } else {
        format!("{runs} {last_shown}\n")
    };
    let _ = std::fs::write(path, next);
    show
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_hint_cadence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("star-hint");
        let day = 24 * 60 * 60;
        let t0 = 1_700_000_000;

        // First two runs: silent. Third run: show.
        assert!(!check_star_hint(&path, t0));
        assert!(!check_star_hint(&path, t0 + 10));
        assert!(check_star_hint(&path, t0 + 20));

        // Even after many runs, don't show again before the 7-day cooldown.
        for i in 1..=10 {
            assert!(!check_star_hint(&path, t0 + 20 + i * 60));
        }

        // Once 7 days have passed (and >= 8 runs accumulated), show again.
        assert!(check_star_hint(&path, t0 + 20 + 7 * day));

        // After showing, even 30 days later, wait until >= 8 runs have happened.
        for _ in 0..7 {
            assert!(!check_star_hint(&path, t0 + 40 * day));
        }
        assert!(check_star_hint(&path, t0 + 40 * day));
    }
}
