//! gw: a lazy MCP gateway. MCP servers and skills stay behind a few meta-tools, and
//! every secret lives in one encrypted, portable vault.

mod audit;
mod bundle;
mod config;
mod downstream;
mod gateway;
mod home;
mod index;
mod keystore;
mod manage;
mod passphrase;
mod policy;
mod sandbox;
mod service;
mod skills;
mod tui;
mod vault;

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;

use anyhow::{Result, bail, ensure};
use clap::{Parser, Subcommand};
use zeroize::Zeroizing;

use home::GwHome;
use vault::{UnlockedWith, Vault};

#[derive(Parser)]
#[command(
    name = "gw",
    version,
    about = "Lazy MCP gateway with an encrypted vault"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Manage the encrypted vault (~/.gw/vault.gw)
    #[command(subcommand)]
    Vault(VaultCmd),
    /// Manage named secrets stored in the vault
    #[command(subcommand)]
    Secret(SecretCmd),
    /// Write a starter config and skills to ~/.gw (keeps existing files)
    Init,
    /// Sign in to a server; its tokens go into the vault
    Auth { server: String },
    /// Refresh the searchable tool list of one server, or all
    Index { server: Option<String> },
    /// Show the service and its servers
    Status,
    /// Stop one server, or the whole service
    Stop { server: Option<String> },
    /// What MCP clients run: connects them to the service, starting it if needed
    Stdio,
    /// Run the service in the foreground (normally started for you)
    Serve {
        #[arg(long)]
        detach: bool,
    },
    /// Open the terminal UI
    Tui,
}

#[derive(Subcommand)]
enum VaultCmd {
    /// Create a new vault protected by a passphrase
    Init,
    /// Unlock with the passphrase and cache the key in the OS keychain
    Unlock,
    /// Remove the cached key; the next use asks for the passphrase
    Lock,
    /// Show where the vault is and what it holds (names only)
    Status,
    /// Change the passphrase (also generates a new key and drops old backups)
    Passwd,
    /// Write a bundle (vault + config + skills) to move to another machine
    Export { file: PathBuf },
    /// Restore a bundle made with `gw vault export`
    Import {
        file: PathBuf,
        /// Replace an existing vault (current files are moved to backups/)
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum SecretCmd {
    /// Store a secret (value is read from a hidden prompt, or from stdin when piped)
    Set { name: String },
    /// Print a secret's value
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
    match cli.command {
        Command::Vault(cmd) => vault_cmd(&home, cmd),
        Command::Secret(cmd) => secret_cmd(&home, cmd),
        Command::Init => manage::init(&home),
        Command::Auth { server } => manage::runtime()?.block_on(manage::auth(&home, &server)),
        Command::Index { server } => {
            manage::runtime()?.block_on(manage::index(&home, server.as_deref()))
        }
        Command::Status => manage::status(&home),
        Command::Stop { server } => manage::stop(&home, server.as_deref()),
        Command::Stdio => service::stdio(&home),
        Command::Serve { detach: true } => service::spawn_detached(&home),
        Command::Serve { detach: false } => manage::runtime()?.block_on(service::run(&home)),
        Command::Tui => tui::run(&home),
    }
}

fn open(home: &GwHome) -> Result<Vault> {
    let keys = keystore::default_store()?;
    Vault::open(home, keys.as_ref(), passphrase::existing)
}

fn vault_cmd(home: &GwHome, cmd: VaultCmd) -> Result<()> {
    let keys = keystore::default_store()?;
    match cmd {
        VaultCmd::Init => {
            ensure!(
                !Vault::exists(home),
                "a vault already exists at {}",
                home.vault().display()
            );
            let pass = passphrase::new("GW_PASSPHRASE")?;
            Vault::init(home, keys.as_ref(), &pass)?;
            println!("Created {}", home.vault().display());
            println!("Key cached in: {}", keys.name());
            println!(
                "Keep the passphrase somewhere safe: it is the only way to open this vault on another machine."
            );
        }
        VaultCmd::Unlock => {
            let v = Vault::open(home, keys.as_ref(), passphrase::existing)?;
            match v.unlocked_with {
                UnlockedWith::CachedKey => println!("Already unlocked ({}).", keys.name()),
                UnlockedWith::Passphrase => println!("Unlocked; key cached in {}.", keys.name()),
            }
        }
        VaultCmd::Lock => {
            if vault::forget_cached_key(home, keys.as_ref())? {
                println!("Cached key removed from {}.", keys.name());
            } else {
                println!("No cached key found.");
            }
        }
        VaultCmd::Status => {
            println!("home:        {}", home.root().display());
            println!(
                "vault:       {} ({})",
                home.vault().display(),
                if Vault::exists(home) {
                    "exists"
                } else {
                    "missing"
                }
            );
            let cached = vault::has_cached_key(home, keys.as_ref())?;
            println!(
                "key cache:   {} ({})",
                keys.name(),
                if cached { "unlocked" } else { "locked" }
            );
            println!("backups:     {}", vault::list_backups(home)?.len());
            // Only show contents when that needs no prompt.
            if cached && Vault::exists(home) {
                let v = Vault::open(home, keys.as_ref(), || bail!("locked"))?;
                println!("secrets:     {}", v.data.secrets.len());
                println!("token files: {} server(s)", v.data.files.len());
            }
        }
        VaultCmd::Passwd => {
            let mut v = Vault::open(home, keys.as_ref(), passphrase::existing)?;
            if v.unlocked_with == UnlockedWith::CachedKey {
                // Changing the passphrase should prove you know the current one.
                v = Vault::open(home, &keystore::NoKeyStore, passphrase::existing)?;
            }
            let pass = passphrase::new("GW_NEW_PASSPHRASE")?;
            v.rekey(keys.as_ref(), &pass)?;
            println!("Passphrase changed and vault re-keyed; old backups deleted.");
        }
        VaultCmd::Export { file } => {
            let names = bundle::export(home, &file)?;
            println!("Wrote {} ({})", file.display(), names.join(", "));
            println!("On the other machine: `gw vault import <file>`, then `gw vault unlock`.");
        }
        VaultCmd::Import { file, force } => {
            let names = bundle::import(home, &file, force)?;
            println!(
                "Imported {} file(s) into {}",
                names.len(),
                home.root().display()
            );
            println!("Run `gw vault unlock` to cache the key on this machine.");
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

fn read_secret_value(name: &str) -> Result<Zeroizing<String>> {
    let value = if std::io::stdin().is_terminal() {
        Zeroizing::new(rpassword::prompt_password(format!("Value for {name}: "))?)
    } else {
        let mut s = Zeroizing::new(String::new());
        std::io::stdin().read_to_string(&mut s)?;

        Zeroizing::new(s.trim_end_matches(['\r', '\n']).to_owned())
    };
    ensure!(!value.is_empty(), "empty value");
    Ok(value)
}

fn secret_cmd(home: &GwHome, cmd: SecretCmd) -> Result<()> {
    match cmd {
        SecretCmd::Set { name } => {
            valid_name(&name)?;
            let mut v = open(home)?;
            let value = read_secret_value(&name)?;
            let replaced = v.modify(|d| Ok(d.secrets.insert(name.clone(), value.to_string())))?;
            println!(
                "{} secret {name}.",
                if replaced.is_some() {
                    "Updated"
                } else {
                    "Stored"
                }
            );
        }
        SecretCmd::Get { name } => {
            let v = open(home)?;
            let Some(value) = v.data.secrets.get(&name) else {
                bail!("no secret named {name}");
            };
            let mut out = std::io::stdout().lock();
            out.write_all(value.as_bytes())?;
            if out.is_terminal() {
                out.write_all(b"\n")?;
            }
        }
        SecretCmd::List => {
            let v = open(home)?;
            for name in v.data.secrets.keys() {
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
