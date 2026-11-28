mod animation;
mod config;
mod desktop_host;
mod input;
mod renderer;

use std::time::Instant;

use macroquad::prelude::{KeyCode, is_key_pressed, is_quit_requested};
use macroquad::window::{next_frame, screen_height, screen_width};

use animation::{AnimationInput, Parallax, Vec2};
use config::{Config, WINDOW_TITLE};
use desktop_host::DesktopHost;
use renderer::SceneRenderer;

fn window_conf() -> macroquad::conf::Conf {
    let mut miniquad_conf = macroquad::window::Conf {
        window_title: WINDOW_TITLE.to_string(),
        window_width: 1280,
        window_height: 720,
        window_resizable: false,
        ..Default::default()
    };
    // Idle scheduling: no frames are drawn unless the input thread wakes us.
    miniquad_conf.platform.blocking_event_loop = true;
    miniquad_conf.platform.swap_interval = Some(1);

    macroquad::conf::Conf {
        miniquad_conf,
        // We drive wake-ups ourselves from the cursor/exit poller.
        update_on: None,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let config = Config::from_args();
    println!(
        "Seyvra POC: background={}, foreground={}",
        config.background.display(),
        config.foreground.display()
    );

    let hwnd = desktop_host::find_window(WINDOW_TITLE).unwrap_or(0);
    let mut desktop = DesktopHost::new(hwnd);

    match desktop.try_attach(true) {
        Ok(()) => println!("desktop attachment: behind icons"),
        Err(error) => {
            eprintln!("desktop attachment failed ({error}); using normal window fallback");
            if let Err(fallback_error) =
                desktop.fallback_normal_window(desktop_host::primary_monitor_rect())
            {
                eprintln!("fallback window setup failed: {fallback_error}");
            }
        }
    }
    println!(
        "render target: {}",
        if desktop.is_attached() {
            "desktop layer"
        } else {
            "normal window"
        }
    );

    let input = match input::start(hwnd, config.motion.idle_return_secs) {
        Ok(driver) => driver,
        Err(error) => {
            eprintln!("input thread unavailable ({error}); scene will stay centered");
            input::InputDriver::disabled()
        }
    };

    let mut renderer = SceneRenderer::load(&config);
    let mut parallax = Parallax::new(config.motion);
    let mut last_frame = Instant::now();
    let mut announced_pointer = false;

    loop {
        if input.exit_requested() || is_key_pressed(KeyCode::Escape) || is_quit_requested() {
            break;
        }

        let now = Instant::now();
        // Long idle gaps (or a stalled GPU) must not produce a huge jump.
        let dt = (now - last_frame).as_secs_f32().clamp(0.0, 1.0 / 30.0);
        last_frame = now;

        let sample = input.sample();
        if !announced_pointer && sample.sequence > 0 {
            println!("global pointer tracking active");
            announced_pointer = true;
        }
        let viewport = Vec2::new(screen_width(), screen_height());
        let state = parallax.update(
            AnimationInput {
                target: sample.normalized,
                dt,
                returning: sample.returning,
            },
            viewport,
        );

        renderer.draw(state);
        input.set_animating(state.moving);

        next_frame().await;
    }

    input.set_animating(false);
    input.stop();
    if let Err(error) = desktop.shutdown() {
        eprintln!("shutdown warning: {error}");
    }
    println!("Seyvra POC exiting");
}
