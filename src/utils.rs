use chrono::{DateTime, Local};
use colored::Colorize;

pub fn format_status(status: &str) -> String {
    match status.to_lowercase().as_str() {
        "online" => format!("{} ONLINE", "●".green()),
        "offline" => format!("{} OFFLINE", "●".red()),
        "starting" => format!("{} STARTING", "●".yellow()),
        "stopping" => format!("{} STOPPING", "●".yellow()),
        "running" => format!("{} RUNNING", "●".green()),
        "stopped" => format!("{} STOPPED", "●".bright_black()),
        "error" => format!("{} ERROR", "●".red()),
        _ => format!("{} {}", "●".bright_black(), status.to_uppercase()),
    }
}

pub fn format_date(date_str: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(date_str) {
        let local: DateTime<Local> = dt.into();
        local.format("%m/%d/%Y, %I:%M %p").to_string()
    } else {
        date_str.to_string()
    }
}

pub fn format_bytes(bytes: i64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;

    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }

    format!("{:.2} {}", size, UNITS[unit_idx])
}

pub fn truncate(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len - 3])
    }
}

pub fn print_success(msg: &str) {
    println!("{} {}", "✓".green(), msg);
}

pub fn print_error(msg: &str) {
    eprintln!("{} {}", "✗".red(), msg);
}

pub fn print_info(msg: &str) {
    println!("{} {}", "ℹ".blue(), msg);
}

pub fn print_section(title: &str) {
    println!("\n{}", title.bold().white());
    println!("{}", "─".repeat(title.len()).bright_black());
}
