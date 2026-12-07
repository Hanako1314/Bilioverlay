use anyhow::Result;
use bilioverlay::{app::Application, config::Config};

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_target(false).init();

    let config = Config::load()?;
    Application::new(config).run()
}
