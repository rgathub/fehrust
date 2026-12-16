mod actions;
mod animation;
mod app;
mod config;
mod exif;
mod filelist;
mod filewatcher;
mod format;
mod http;
mod image_loader;
mod info_command;
mod input;
mod jpeg_rotate;
mod keybindings;
mod menu;
mod metrics;
mod overlay;
mod paths;
mod renderer;
mod slideshow;
mod thumbnail;
mod transforms;
mod video;
mod wallpaper;
mod window;

use clap::Parser;
use config::Options;

fn main() {
    let options = Options::parse().with_implied_flags();

    if let Err(e) = app::run(options) {
        eprintln!("fehrust: {e}");
        std::process::exit(1);
    }
}
