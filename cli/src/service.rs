//! Runs `notetide watch` in the background with systemd, which most Linux systems have.

use std::env::{current_exe, var_os};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::DO_NOT_RESTART;

const TEMPLATE: &str = "notetide@.service";

pub fn install(folder: &Path) -> Result<()> {
	let program = current_exe().context("Cannot find this program")?;
	let program = program.to_str().context("This program's path is not valid text")?;
	if program.contains(['"', '\\', '\n', '%', '$']) {
		bail!("Move this program to a path without special characters first: {program}");
	}
	let units = units()?;
	fs::create_dir_all(&units).with_context(|| format!("Cannot create {}", units.display()))?;
	// systemd puts the folder in place of %f.
	let unit = format!(
		"[Unit]\nDescription=Keeps %f in sync\n\n[Service]\nExecStart=\"{program}\" watch %f\nRestart=on-failure\nRestartSec=10\nRestartPreventExitStatus={DO_NOT_RESTART}\n\n[Install]\nWantedBy=default.target\n"
	);
	let path = units.join(TEMPLATE);
	fs::write(&path, unit).with_context(|| format!("Cannot write {}", path.display()))?;
	let name = instance(folder)?;
	systemctl(&["daemon-reload"])?;
	systemctl(&["enable", &name])?;
	// Also starts a newer version of this program, if it was running already.
	systemctl(&["restart", &name])
}

pub fn uninstall(folder: &Path) -> Result<()> {
	systemctl(&["disable", "--now", &instance(folder)?])
}

fn units() -> Result<PathBuf> {
	let config = var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(var_os("HOME")?).join(".config")));
	Ok(config.context("HOME is not set")?.join("systemd/user"))
}

/// The name of the service for one folder.
fn instance(folder: &Path) -> Result<String> {
	let folder = folder.canonicalize().with_context(|| format!("Cannot find {}", folder.display()))?;
	let output = Command::new("systemd-escape").arg("--path").arg(format!("--template={TEMPLATE}")).arg(&folder).output();
	let output = output.context("This needs systemd. Without it, run \"notetide watch\" when you log in")?;
	if !output.status.success() {
		bail!("systemd cannot use this folder's name: {}", String::from_utf8_lossy(&output.stderr).trim());
	}
	Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn systemctl(arguments: &[&str]) -> Result<()> {
	let status = Command::new("systemctl").arg("--user").args(arguments).status().context("Cannot run systemctl")?;
	if !status.success() {
		bail!("systemctl --user {} failed", arguments.join(" "));
	}
	Ok(())
}
