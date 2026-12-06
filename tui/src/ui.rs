//! Rendering. Pure functions of `&App` - no state lives here.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, List, ListItem, Paragraph};
use ratatui::Frame;

use crate::app::{App, Screen};

pub fn draw(app: &App, f: &mut Frame) {
    match app.screen {
        Screen::DeviceList => draw_device_list(app, f),
        Screen::MethodSelect => draw_method_select(app, f),
        Screen::Confirm => draw_confirm(app, f),
        Screen::Progress => draw_progress(app, f),
        Screen::Result => draw_result(app, f),
    }
}

fn title_bar(text: &str) -> Paragraph<'_> {
    Paragraph::new(text)
        .style(Style::default().add_modifier(Modifier::BOLD))
        .block(Block::default().borders(Borders::ALL).title(" scrambled "))
}

fn help_bar(text: &str) -> Paragraph<'_> {
    Paragraph::new(text).style(Style::default().fg(Color::DarkGray))
}

fn body_layout(area: Rect) -> std::rc::Rc<[Rect]> {
    Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(area)
}

fn draw_device_list(app: &App, f: &mut Frame) {
    let chunks = body_layout(f.area());
    f.render_widget(title_bar("select device(s) to erase"), chunks[0]);

    let items: Vec<ListItem> = if app.devices.is_empty() {
        vec![ListItem::new(
            app.status
                .clone()
                .unwrap_or_else(|| "no devices found".into()),
        )]
    } else {
        app.devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let mark = if app.selected.contains(&i) {
                    "[x]"
                } else {
                    "[ ]"
                };
                let boot = if d.is_boot_device {
                    "  (BOOT - will be refused)"
                } else {
                    ""
                };
                let line = format!(
                    "{mark} {}  {:?}  {}  {} bytes{boot}",
                    d.path, d.kind, d.model, d.size_bytes
                );
                let style = if i == app.device_cursor {
                    Style::default().add_modifier(Modifier::REVERSED)
                } else if d.is_boot_device {
                    Style::default().fg(Color::Red)
                } else {
                    Style::default()
                };
                ListItem::new(line).style(style)
            })
            .collect()
    };
    let list = List::new(items).block(Block::default().borders(Borders::ALL).title("Devices"));
    f.render_widget(list, chunks[1]);

    f.render_widget(
        help_bar("[space] toggle select  [enter] next  [r] refresh  [q] quit"),
        chunks[2],
    );
}

fn draw_method_select(app: &App, f: &mut Frame) {
    let chunks = body_layout(f.area());
    f.render_widget(
        title_bar(&format!(
            "choose a method for {} selected device(s)",
            app.selected.len()
        )),
        chunks[0],
    );

    let items: Vec<ListItem> = app
        .methods
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            let style = if i == app.method_cursor {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            };
            ListItem::new(name.clone()).style(style)
        })
        .collect();
    let list = List::new(items).block(Block::default().borders(Borders::ALL).title("Method"));
    f.render_widget(list, chunks[1]);

    f.render_widget(help_bar("[enter] next  [esc] back  [q] back"), chunks[2]);
}

fn draw_confirm(app: &App, f: &mut Frame) {
    let chunks = body_layout(f.area());
    f.render_widget(title_bar("confirm"), chunks[0]);

    let mut lines = vec![Line::from(Span::styled(
        "The following device(s) will be PERMANENTLY ERASED:",
        Style::default().add_modifier(Modifier::BOLD),
    ))];
    for d in app.selected_devices() {
        lines.push(Line::from(format!(
            "  {}  {:?}  {}  {} bytes",
            d.path, d.kind, d.model, d.size_bytes
        )));
    }
    lines.push(Line::from(""));
    if let Some(method) = &app.chosen_method {
        lines.push(Line::from(format!("Method: {method:?}")));
    }
    if let Some(err) = &app.confirm_error {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            err.clone(),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }

    let body = Paragraph::new(lines).block(Block::default().borders(Borders::ALL));
    f.render_widget(body, chunks[1]);

    let help = if app.confirm_error.is_some() {
        "[esc]/[n] back - cannot proceed"
    } else {
        "[y] ERASE  [n]/[esc] cancel"
    };
    f.render_widget(help_bar(help), chunks[2]);
}

fn draw_progress(app: &App, f: &mut Frame) {
    let chunks = body_layout(f.area());
    f.render_widget(
        title_bar(&format!(
            "erasing device {} of {}",
            app.current + 1,
            app.queue.len()
        )),
        chunks[0],
    );

    let inner = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(0)])
        .split(chunks[1]);

    let device = app.queue.get(app.current);
    let label = match device {
        Some(d) => format!("{}  {}", d.path, app.current_phase.label()),
        None => "done".to_string(),
    };
    let gauge = Gauge::default()
        .block(Block::default().borders(Borders::ALL).title(label))
        .gauge_style(Style::default().fg(Color::Yellow))
        .ratio(app.current_progress.clamp(0.0, 1.0) as f64);
    f.render_widget(gauge, inner[0]);

    let completed: Vec<ListItem> = app
        .results
        .iter()
        .map(|r| {
            let status = if r.erased && r.verified {
                "ok"
            } else if r.erased {
                "erased, verify failed"
            } else {
                "FAILED"
            };
            ListItem::new(format!("{}  {status}", r.device.path))
        })
        .collect();
    let list =
        List::new(completed).block(Block::default().borders(Borders::ALL).title("Completed"));
    f.render_widget(list, inner[1]);

    f.render_widget(help_bar("working - please wait"), chunks[2]);
}

fn draw_result(app: &App, f: &mut Frame) {
    let chunks = body_layout(f.area());
    f.render_widget(title_bar("done"), chunks[0]);

    let items: Vec<ListItem> = app
        .results
        .iter()
        .map(|r| {
            let (status, color) = if r.erased && r.verified {
                ("ok".to_string(), Color::Green)
            } else if r.erased {
                ("erased, verify failed".to_string(), Color::Yellow)
            } else {
                (
                    format!("FAILED: {}", r.error.clone().unwrap_or_default()),
                    Color::Red,
                )
            };
            ListItem::new(format!("{}  {status}", r.device.path)).style(Style::default().fg(color))
        })
        .collect();
    let list = List::new(items).block(Block::default().borders(Borders::ALL).title("Results"));
    f.render_widget(list, chunks[1]);

    f.render_widget(help_bar("[enter] back to device list  [q] quit"), chunks[2]);
}
