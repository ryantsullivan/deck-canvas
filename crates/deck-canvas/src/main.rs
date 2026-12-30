//! The deck-canvas engine: the shared canvas engine with the deck module.

use std::sync::Arc;

use canvas_engine::{Engine, EngineConfig};
use deck_canvas::packs::Places;
use deck_canvas::{DeckModule, Packs};

/// The port tried first for the canvas page.
const DEFAULT_PORT: u16 = 4418;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let build = option_env!("DECK_CANVAS_BUILD").unwrap_or("dev");
    let mut config =
        EngineConfig::from_env("deck-canvas", env!("CARGO_PKG_VERSION"), build, DEFAULT_PORT);
    config.instructions = deck_canvas::INSTRUCTIONS.to_string();
    if config.web_dir.is_none() {
        // In the plugin, the canvas page sits beside the binary: scripts/../web.
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent()?.parent().map(|p| p.join("web")))
            .filter(|web| web.join("index.html").is_file());
        config.web_dir = beside;
    }
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("hook") {
        let event = args.next().unwrap_or_default();
        let code =
            deck_canvas::hooks::main(&event, config.root, &config.state_dir, config.web_dir).await;
        std::process::exit(code);
    }
    let packs = Packs::read(&Places::find(&config.root));
    for problem in &packs.problems {
        eprintln!("{problem}");
    }
    let fonts = packs.fonts();
    let module = Arc::new(DeckModule::new(config.root.clone(), packs));
    let engine = Engine::new(config, vec![module], fonts)?;
    canvas_engine::run(engine).await
}
