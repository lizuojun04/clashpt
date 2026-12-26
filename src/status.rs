use crate::{api::Endpoint, service::ProfileInfo, settings::Settings};
use anyhow::Result;
use crossterm::style::Stylize;
use ratatui::{style::Style, text::{Line, Span}};
use std::{io::{self, IsTerminal, Write}, path::Path};

pub(crate) fn print(endpoint: Option<Endpoint>, running: bool, json: bool, config: Option<&Path>) -> Result<()> {
    let mixed_address = endpoint.as_ref().map(|e| format!("127.0.0.1:{}", e.mixed_port));
    let proxy = mixed_address.as_ref().map(|address| format!("http://{address}"));
    let controller = endpoint.map(|e| format!("unix://{}", e.socket.display()));
    let stdout = io::stdout();
    let mut output = stdout.lock();
    if json {
        writeln!(output, "{}", serde_json::json!({ "running": running, "proxy": proxy, "controller": controller }))?;
        return Ok(());
    }

    let settings = Settings::load(config)?;
    let mut lines = vec![marked_line(&settings, running, state_name(running), use_color(&stdout))];
    let socks = mixed_address.map(|address| format!("socks5h://{address}"));
    let addresses = [
        ("HTTP proxy", proxy),
        ("SOCKS5 proxy", socks),
        ("Control API", controller),
    ];
    let label_width = addresses.iter().filter(|(_, address)| address.is_some())
        .map(|(label, _)| label.len()).max().unwrap_or(0);
    for (label, address) in addresses {
        if let Some(address) = address {
            let line = format!("{label:<label_width$}: {address}");
            lines.push((line.clone(), line));
        }
    }

    write_box(&mut output, lines)
}

pub(crate) fn print_nodes(groups: &[crate::api::Group]) -> Result<()> {
    let settings = Settings::load(None)?;
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let symbol = settings.indicators.active_node.as_str();
    let blank = " ".repeat(Line::raw(symbol).width());
    let selected = if use_color(&stdout) && !symbol.is_empty() {
        symbol.with(settings.theme.active_node_indicator.into()).to_string()
    } else {
        symbol.to_owned()
    };
    for group in groups {
        writeln!(output, "{} ({})", group.name, group.kind)?;
        for node in &group.all {
            let marker = if node == &group.now { &selected } else { &blank };
            writeln!(output, "  {marker} {node}")?;
        }
    }
    Ok(())
}

pub(crate) fn print_profiles(profiles: &[ProfileInfo], config: Option<&Path>) -> Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    if profiles.is_empty() {
        let text = String::from("No saved profiles");
        return write_box(&mut output, vec![(text.clone(), text)]);
    }

    let settings = Settings::load(config)?;
    let (header, rows) = profile_rows(profiles, &settings);
    let colored = use_color(&stdout);
    let lines = std::iter::once(header).chain(rows).map(|line| {
        let plain = line.to_string();
        let styled = line.spans.iter().map(|span| {
            if colored && let Some(color) = span.style.fg && !span.content.is_empty() {
                span.content.as_ref().with(color.into()).to_string()
            } else {
                span.content.to_string()
            }
        }).collect::<String>();
        (plain, styled)
    }).collect();
    write_box(&mut output, lines)
}

pub(crate) fn profile_rows(profiles: &[ProfileInfo], settings: &Settings) -> (Line<'static>, Vec<Line<'static>>) {
    let indicators = &settings.indicators;
    let theme = &settings.theme;
    let marker = indicators.active_profile();
    let width = |text: &str| Line::raw(text).width();
    let marker_width = width(marker) + usize::from(!marker.is_empty());
    let name_width = profiles.iter().map(|p| width(&p.name)).max().unwrap_or(0).max("Profile".len());
    let dot_width = width(&indicators.running).max(width(&indicators.stopped));
    let status_width = dot_width + usize::from(dot_width > 0) + "running".len();
    let header = Line::raw(format!(
        "{}{:<name_width$}  {:<status_width$}  {:<15}  Source",
        " ".repeat(marker_width), "Profile", "Status", "Proxy",
    ));
    let rows = profiles.iter().map(|profile| {
        let arrow = if profile.active { marker } else { "" };
        let dot = indicators.service(profile.running);
        let name_padding = " ".repeat(name_width - width(&profile.name));
        let dot_padding = " ".repeat(dot_width - width(dot) + usize::from(dot_width > 0));
        let state = state_name(profile.running);
        Line::from(vec![
            Span::styled(arrow.to_owned(), Style::new().fg(theme.profile_indicator())),
            Span::raw(" ".repeat(marker_width - width(arrow))),
            Span::raw(format!("{}{name_padding}  ", profile.name)),
            Span::styled(dot.to_owned(), Style::new().fg(theme.service_indicator(profile.running))),
            Span::raw(format!("{dot_padding}{state}  127.0.0.1:{:<5}  {}", profile.mixed_port, profile.source)),
        ])
    }).collect();
    (header, rows)
}

pub(crate) fn write_box(output: &mut impl Write, lines: Vec<(String, String)>) -> Result<()> {
    let widths = lines.iter().map(|(plain, _)| Line::raw(plain).width()).collect::<Vec<_>>();
    let width = widths.iter().copied().max().unwrap_or(0);
    let rule = "─".repeat(width + 2);
    writeln!(output, "╭{rule}╮")?;
    for ((_, styled), line_width) in lines.into_iter().zip(widths) {
        writeln!(output, "│ {styled}{} │", " ".repeat(width - line_width))?;
    }
    writeln!(output, "╰{rule}╯")?;
    Ok(())
}

pub(crate) fn print_state(running: bool) -> Result<()> {
    print_marked(running, state_name(running))
}

pub(crate) fn print_success(message: &str) -> Result<()> {
    print_marked(true, message)
}

pub(crate) fn print_failure(message: &str) -> Result<()> {
    let stderr = io::stderr();
    let (_, line) = operation_line(false, message, &stderr);
    writeln!(stderr.lock(), "{line}")?;
    Ok(())
}

fn print_marked(running: bool, message: &str) -> Result<()> {
    let stdout = io::stdout();
    let (_, line) = operation_line(running, message, &stdout);
    writeln!(stdout.lock(), "{line}")?;
    Ok(())
}

pub(crate) fn operation_line(running: bool, message: &str, stream: &impl IsTerminal) -> (String, String) {
    // Presentation settings must not prevent service or profile operations.
    let settings = Settings::load(None).unwrap_or_default();
    marked_line(&settings, running, message, use_color(stream))
}

fn state_name(running: bool) -> &'static str {
    if running { "running" } else { "stopped" }
}

fn marked_line(settings: &Settings, running: bool, message: &str, use_color: bool) -> (String, String) {
    let symbol = settings.indicators.service(running);
    let plain_state = if symbol.is_empty() { message.to_owned() } else { format!("{symbol} {message}") };
    let styled_state = if use_color && !symbol.is_empty() {
        let color = settings.theme.service_indicator(running);
        format!("{} {message}", symbol.with(color.into()))
    } else {
        plain_state.clone()
    };

    (plain_state, styled_state)
}

fn use_color(stream: &impl IsTerminal) -> bool {
    stream.is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
}
