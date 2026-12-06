//! DBAN-style full-screen UI: pick device(s), pick a method, confirm,
//! watch progress, see results. Built on ratatui/crossterm.
//!
//! Erase/verify runs synchronously on the main thread - the progress
//! callback redraws directly, so the screen updates live during a long
//! erase, but keyboard input isn't polled again until the whole queue
//! finishes. True cancellation would need the work on a background
//! thread with a channel back to the UI; a reasonable follow-up, not
//! needed for this first version.

mod app;
mod ui;

use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use scrambled_core::BlockDevice;
use scrambled_hal::platform;

use app::{App, DeviceResult, Phase, Screen};

type Term = Terminal<CrosstermBackend<io::Stdout>>;

fn main() -> io::Result<()> {
    let mut terminal = init_terminal()?;
    let result = run(&mut terminal);
    restore_terminal(&mut terminal)?;
    result
}

fn init_terminal() -> io::Result<Term> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    Terminal::new(CrosstermBackend::new(stdout))
}

fn restore_terminal(terminal: &mut Term) -> io::Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    Ok(())
}

fn run(terminal: &mut Term) -> io::Result<()> {
    let mut app = App::new();

    loop {
        terminal.draw(|f| ui::draw(&app, f))?;

        if app.screen == Screen::Progress {
            run_queue(&mut app, terminal)?;
            app.screen = Screen::Result;
            continue;
        }

        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    app.handle_key(key.code);
                }
            }
        }

        if app.should_quit {
            break;
        }
    }

    Ok(())
}

/// Processes `app.queue` one device at a time: best-effort hidden-area
/// removal, then erase (redrawing live via the progress callback), then
/// verify. A failure on one device is recorded and the queue moves on
/// to the next rather than aborting the whole batch.
fn run_queue(app: &mut App, terminal: &mut Term) -> io::Result<()> {
    let method = app
        .chosen_method
        .clone()
        .expect("a method is always chosen before entering Progress");

    for i in 0..app.queue.len() {
        app.current = i;
        app.current_phase = Phase::Preparing;
        app.current_progress = 0.0;
        terminal.draw(|f| ui::draw(app, f))?;

        let info = app.queue[i].clone();
        let mut dev = platform::Device::open(info.clone());
        let _ = dev.unhide_full_capacity(); // best-effort; many devices have nothing to unhide

        app.current_phase = Phase::Erasing;
        terminal.draw(|f| ui::draw(app, f))?;

        let erase_result = {
            let mut progress_cb = |p: f32| {
                app.current_progress = p;
                let _ = terminal.draw(|f| ui::draw(app, f));
            };
            dev.erase(method.clone(), &mut progress_cb)
        };

        let mut result = DeviceResult {
            device: info,
            erased: erase_result.is_ok(),
            verified: false,
            error: erase_result.as_ref().err().map(|e| e.to_string()),
        };

        if erase_result.is_ok() {
            app.current_phase = Phase::Verifying;
            terminal.draw(|f| ui::draw(app, f))?;
            match dev.verify(method.clone()) {
                Ok(()) => result.verified = true,
                Err(e) => {
                    result.error.get_or_insert_with(|| e.to_string());
                }
            }
        }

        app.results.push(result);
    }

    Ok(())
}
