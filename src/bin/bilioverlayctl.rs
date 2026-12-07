use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use anyhow::{Context, Result, bail};
use bilioverlay::config::Config;
use bilioverlay::control::ControlCommand;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "bilioverlayctl", about = "Control the BiliOverlay process")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Show,
    Compact,
    Hide,
    Toggle,
    Status,
    Pause,
    Resume,
}

impl From<Command> for ControlCommand {
    fn from(value: Command) -> Self {
        match value {
            Command::Show => Self::Show,
            Command::Compact => Self::Compact,
            Command::Hide => Self::Hide,
            Command::Toggle => Self::Toggle,
            Command::Status => Self::Status,
            Command::Pause => Self::Pause,
            Command::Resume => Self::Resume,
        }
    }
}

fn main() -> Result<()> {
    let command = ControlCommand::from(Cli::parse().command);
    let socket_path = Config::load()?.socket_path()?;
    let mut stream = UnixStream::connect(&socket_path)
        .with_context(|| format!("cannot connect to {}", socket_path.display()))?;
    stream
        .write_all(format!("{}\n", command.as_str()).as_bytes())
        .context("failed to send control command")?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .context("failed to read control response")?;
    print!("{response}");
    if response.starts_with("error:") {
        bail!(response.trim_end().to_string());
    }
    Ok(())
}
