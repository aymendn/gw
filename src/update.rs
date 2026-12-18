//! Update the executable from GitHub release assets.
use crate::{home::GwHome, manage};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

const REPO: &str = "https://api.github.com/repos/aymendn/gw/releases/latest";

async fn fetch(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    Ok(client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?
        .to_vec())
}

pub async fn run(home: &GwHome) -> Result<()> {
    let exe = std::env::current_exe().context("locating the running gw executable")?;
    run_at(home, &exe, env!("CARGO_PKG_VERSION")).await
}

async fn run_at(home: &GwHome, exe: &Path, installed_version: &str) -> Result<()> {
    if is_homebrew(exe) {
        println!("This installation is managed by Homebrew. Run: brew upgrade gw");
        return Ok(());
    }
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        _ => bail!("No release is available for this platform; build gw from source"),
    };
    let client = reqwest::Client::builder()
        .user_agent("gw updater")
        .build()?;
    let release: serde_json::Value = serde_json::from_slice(&fetch(&client, REPO).await?)?;
    let tag = release["tag_name"]
        .as_str()
        .context("release has no version")?;
    let latest =
        Version::parse(tag.strip_prefix('v').unwrap_or(tag)).context("invalid release version")?;
    let current = Version::parse(installed_version)?;
    if latest <= current {
        println!("gw {current} is up to date (latest: {latest}).");
        return Ok(());
    }
    let name = format!("gw-{target}.tar.gz");
    let assets = release["assets"]
        .as_array()
        .context("release has no assets")?;
    let asset_url = |name: &str| -> Result<String> {
        let url = assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name))
            .and_then(|a| a["browser_download_url"].as_str())
            .context("release asset missing")?;
        ensure!(
            url.starts_with("https://github.com/aymendn/gw/releases/download/"),
            "unexpected release asset URL"
        );
        Ok(url.to_owned())
    };
    println!("Downloading gw {latest}...");
    let archive = fetch(&client, &asset_url(&name)?).await?;
    let checksum = fetch(&client, &asset_url(&format!("{name}.sha256"))?).await?;
    verify(&archive, &checksum)?;
    let parent = exe.parent().context("executable has no parent directory")?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)
        .context("cannot write to gw's install directory")?;
    let decoder = flate2::read::GzDecoder::new(archive.as_slice());
    let mut tar = tar::Archive::new(decoder);
    let mut found = false;
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.path()?.as_ref() == Path::new("gw") && entry.header().entry_type().is_file() {
            ensure!(!found, "release contains duplicate binaries");
            ensure!(
                entry.size() <= 200 * 1024 * 1024,
                "release binary is too large"
            );
            std::io::copy(&mut entry, &mut staged)?;
            found = true;
        }
    }
    ensure!(found, "release does not contain gw");
    staged
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    staged.as_file().sync_all()?;
    manage::stop(home, None).context("stopping the running gw service")?;
    staged
        .persist(exe)
        .map_err(|e| e.error)
        .context("replacing gw executable")?;
    println!("Updated gw {current} to {latest}.");
    Ok(())
}

fn is_homebrew(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == "Cellar")
}

fn verify(data: &[u8], checksum: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(checksum)?;
    let expected = text.split_whitespace().next().context("empty checksum")?;
    let actual = format!("{:x}", Sha256::digest(data));
    ensure!(
        expected == actual,
        "release checksum does not match; nothing was installed"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    // Explicitly run this network test to download and execute the actual latest release.
    #[test]
    #[ignore = "downloads the current GitHub release"]
    fn live_release_updates_disposable_executable() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path().join("home"));
        let executable = dir.path().join("gw");
        fs::write(&executable, b"old binary").unwrap();
        let rt = crate::manage::runtime().unwrap();
        rt.block_on(run_at(&home, &executable, "0.0.0")).unwrap();
        let output = std::process::Command::new(&executable)
            .arg("--version")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8(output.stdout).unwrap().starts_with("gw "));
    }
    #[test]
    fn checksum_rejects_corruption() {
        let sum = format!("{:x}  gw.tar.gz\n", Sha256::digest(b"good"));
        assert!(verify(b"good", sum.as_bytes()).is_ok());
        assert!(verify(b"bad", sum.as_bytes()).is_err());
    }
    #[test]
    fn identifies_homebrew_cellar() {
        assert!(is_homebrew(Path::new("/opt/homebrew/Cellar/gw/1/bin/gw")));
        assert!(!is_homebrew(Path::new("/home/user/.local/bin/gw")));
    }
}
