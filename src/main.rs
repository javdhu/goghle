use std::{error::Error, fs};

use goghle::{
    PRODUCT_NAME,
    app::App,
    catalog::CatalogWorker,
    scanner::ScannerWorker,
    settings::{AppPaths, SettingsStore},
};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

fn main() -> Result<(), Box<dyn Error>> {
    init_logging();

    let paths = AppPaths::discover()?;
    fs::create_dir_all(&paths.config_dir)?;
    fs::create_dir_all(&paths.data_dir)?;
    fs::create_dir_all(&paths.cache_dir)?;

    let settings_store = SettingsStore::new(&paths);
    let user_settings = match settings_store.load() {
        Ok(settings) => settings,
        Err(error) => {
            warn!(
                %error,
                path = %settings_store.path().display(),
                "could not load settings; using defaults"
            );
            Default::default()
        }
    };
    let window_settings = App::window_settings(&user_settings);
    let cache_dir = paths.cache_dir.clone();
    let catalog = CatalogWorker::open(&paths.data_dir)?;
    let (scanner, scanner_events) = ScannerWorker::new(catalog.clone())?;

    info!(product = PRODUCT_NAME, "starting Goghle");

    iced::application(
        move || {
            App::new(
                user_settings.clone(),
                settings_store.clone(),
                cache_dir.clone(),
                catalog.clone(),
                scanner.clone(),
                scanner_events.clone(),
            )
        },
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(App::theme)
    // Clear to transparent so the blurred desktop shows through translucent
    // chrome; opaque surfaces (canvas, stage) paint their own fills.
    .style(|_app, _theme| iced::theme::Style {
        background_color: iced::Color::TRANSPARENT,
        text_color: goghle::ui::style::INK,
    })
    .subscription(App::subscription)
    .window(window_settings)
    .run()?;

    Ok(())
}

fn init_logging() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("goghle=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}
