//! gw: all your apps for every AI agent, behind one small gateway. Nothing loads until
//! asked for, and every secret lives in one encrypted, portable vault.

mod agents;
mod audit;
mod bundle;
mod catalog;
mod config;
mod downstream;
mod gateway;
mod home;
mod human;
mod index;
mod keystore;
mod login;
mod manage;
mod passphrase;
mod policy;
mod sandbox;
mod service;
mod skills;
mod trust;
mod tui;
mod vault;

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;

use age::secrecy::ExposeSecret;
use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use zeroize::Zeroizing;

use home::GwHome;
use vault::{UnlockedWith, Vault};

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
    /// Get started: create the vault and connect your AI agents
    Setup {
        /// Don't touch any AI agent's settings
        #[arg(long)]
        no_agents: bool,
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
    /// Instructions for AI agents
    Guide,
    /// Connect gw to every AI agent on this machine
    Agents {
        /// Disconnect instead
        #[arg(long)]
        remove: bool,
    },
    /// Manage API keys and other secrets
    #[command(subcommand)]
    Secret(SecretCmd),
    /// Manage the encrypted vault
    #[command(subcommand)]
    Vault(VaultCmd),
    /// Refresh the searchable tool list of one app, or all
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
enum VaultCmd {
    /// Get a new recovery code (the old one stops working)
    Recovery,
    /// Use a passphrase of your own instead of a recovery code
    Passwd,
    /// Open the vault with your recovery code, and keep it open on this computer
    Unlock,
    /// Make this computer ask for the recovery code again
    Lock,
    /// Show where the vault is and what it holds (never values)
    Status,
    /// Write everything to one file, to move to another computer (stays encrypted)
    Export { file: PathBuf },
    /// Restore a file made with `gw vault export`
    Import {
        file: PathBuf,
        /// Replace an existing vault (current files are moved to backups/)
        #[arg(long)]
        force: bool,
    },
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
    let rt = manage::runtime;
    match cli.command {
        Command::Setup { no_agents } => manage::setup(&home, !no_agents),
        Command::Apps { query } => manage::list_apps(&home, &query.join(" ")),
        Command::Add(args) => rt()?.block_on(manage::add(&home, args)),
        Command::Remove { server } => manage::remove(&home, &server),
        Command::Auth { server } => rt()?.block_on(manage::auth(&home, &server)),
        Command::Status => manage::status(&home),
        Command::Tui => tui::run(&home),
        Command::Guide => manage::guide(&home),
        Command::Agents { remove } => agents::run(remove),
        Command::Secret(cmd) => secret_cmd(&home, cmd),
        Command::Vault(cmd) => vault_cmd(&home, cmd),
        Command::Index { server } => rt()?.block_on(manage::index(&home, server.as_deref())),
        Command::Stop { server } => manage::stop(&home, server.as_deref()),
        Command::Stdio => service::stdio(&home),
        Command::Serve { detach: true } => service::spawn_detached(&home),
        Command::Serve { detach: false } => rt()?.block_on(service::run(&home)),
    }
}

fn open(home: &GwHome) -> Result<Vault> {
    let keys = keystore::default_store()?;
    Vault::open(home, keys.as_ref(), passphrase::existing)
}

fn vault_cmd(home: &GwHome, cmd: VaultCmd) -> Result<()> {
    let keys = keystore::default_store()?;
    match cmd {
        VaultCmd::Recovery => manage::new_recovery_code(home)?,
        VaultCmd::Passwd => manage::change_passphrase(home)?,
        VaultCmd::Unlock => match open(home)?.unlocked_with {
            UnlockedWith::CachedKey => println!("Already open ({}).", keys.name()),
            UnlockedWith::Passphrase => println!("Open; key kept in {}.", keys.name()),
        },
        VaultCmd::Lock => match vault::forget_cached_key(home, keys.as_ref())? {
            true => println!("Locked: key removed from {}.", keys.name()),
            false => println!("It was already locked."),
        },
        VaultCmd::Status => {
            println!("folder:      {}", home.root().display());
            if !Vault::exists(home) {
                println!("vault:       none yet (run `gw setup`)");
                return Ok(());
            }
            let cached = vault::has_cached_key(home, keys.as_ref())?;
            let state = if cached { "open" } else { "locked" };
            println!("vault:       {} ({state})", home.vault().display());
            println!("key kept in: {}", keys.name());
            println!("backups:     {}", vault::list_backups(home)?.len());
            // Only when that needs no question.
            if cached {
                let v = Vault::open(home, keys.as_ref(), || bail!("locked"))?;
                println!("secrets:     {}", v.data.secrets.len());
                println!("sign-ins:    {}", v.data.logins.len() + v.data.files.len());
                let saved = if v.data.recovery_saved {
                    "saved"
                } else {
                    "NOT saved: run `gw vault recovery`"
                };
                println!("recovery:    {saved}");
            }
        }
        VaultCmd::Export { file } => {
            let names = bundle::export(home, &file)?;
            println!("Wrote {} ({})", file.display(), names.join(", "));
            println!("On the other computer: `gw vault import FILE`, then `gw vault unlock`.");
        }
        VaultCmd::Import { file, force } => {
            let names = bundle::import(home, &file, force)?;
            println!(
                "Imported {} file(s) into {}",
                names.len(),
                home.root().display()
            );
            println!("Now run `gw vault unlock` with your recovery code.");
        }
    }
    Ok(())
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
