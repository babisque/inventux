use inventux_core::disks::{self, Device, DisksError, Usage};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState, Wrap};

use super::widgets::{draw_message, percent_bar, right_aligned};
use crate::format::human_size;

const HEADER: [&str; 6] = [
    "Device",
    "Filesystem",
    "      Size",
    "      Used",
    "Use%",
    "Mounted on",
];
const COLUMN_WIDTHS: [Constraint; 6] = [
    Constraint::Length(18),
    Constraint::Length(11),
    Constraint::Length(10),
    Constraint::Length(10),
    Constraint::Length(13),
    Constraint::Fill(1),
];
const LOW_SPACE_PERCENT: u64 = 90;

pub struct DisksScreen {
    disks: Result<Vec<Device>, DisksError>,
    table: TableState,
}

struct Entry<'a> {
    branch: String,
    device: &'a Device,
}

enum UsageState {
    Known(Usage),
    NoAccess,
    SumOfPartitions(u64),
    ShownOnChildren,
    Unknown,
}

impl DisksScreen {
    pub fn load() -> Self {
        Self::new(disks::list_disks())
    }

    pub fn new(disks: Result<Vec<Device>, DisksError>) -> Self {
        let table = TableState::new().with_selected(0);
        Self { disks, table }
    }

    pub fn handle_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Down | KeyCode::Char('j') => self.table.select_next(),
            KeyCode::Up | KeyCode::Char('k') => self.table.select_previous(),
            KeyCode::Char('r') => self.refresh(),
            _ => {}
        }
    }

    pub fn selected_mounted_device(&self) -> Option<&Device> {
        let disks = self.disks.as_ref().ok()?;
        let entries = flatten(disks);
        let selected = entries.get(self.table.selected()?)?;
        let is_mounted = !selected.device.mountpoints.is_empty();
        is_mounted.then_some(selected.device)
    }

    fn refresh(&mut self) {
        self.disks = disks::list_disks();
        if self.table.selected().is_none() {
            self.table.select_first();
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let areas = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(5),
            Constraint::Length(1),
        ]);
        let [main_area, details_area, help_area] = frame.area().layout(&areas);

        let can_open = self.selected_mounted_device().is_some();
        frame.render_widget(help_line(can_open), help_area);
        match &self.disks {
            Ok(disks) if disks.is_empty() => draw_message(frame, main_area, "No disks found."),
            Ok(disks) => {
                let entries = flatten(disks);
                frame.render_stateful_widget(device_table(&entries), main_area, &mut self.table);
                draw_details(frame, details_area, &entries, self.table.selected());
            }
            Err(error) => {
                let message = format!("Could not list the disks: {error}");
                draw_message(frame, main_area, &message);
            }
        }
    }
}

fn flatten(disks: &[Device]) -> Vec<Entry<'_>> {
    let mut entries = Vec::new();
    for disk in disks {
        entries.push(Entry {
            branch: String::new(),
            device: disk,
        });
        push_children(&mut entries, disk, "");
    }
    entries
}

fn push_children<'a>(entries: &mut Vec<Entry<'a>>, parent: &'a Device, indent: &str) {
    let mut remaining = parent.children.len();
    for child in &parent.children {
        remaining -= 1;
        let (connector, continuation) = match remaining {
            0 => ("└ ", "  "),
            _ => ("├ ", "│ "),
        };
        entries.push(Entry {
            branch: format!("{indent}{connector}"),
            device: child,
        });
        let child_indent = format!("{indent}{continuation}");
        push_children(entries, child, &child_indent);
    }
}

fn usage_state(device: &Device) -> UsageState {
    if let Some(usage) = device.usage {
        return UsageState::Known(usage);
    }
    if device.no_access {
        return UsageState::NoAccess;
    }

    let has_children = !device.children.is_empty();
    if has_children && !is_disk(device) {
        return UsageState::ShownOnChildren;
    }
    match device.mounted_used() {
        Some(used) => UsageState::SumOfPartitions(used),
        None => UsageState::Unknown,
    }
}

fn is_disk(device: &Device) -> bool {
    device.kind == "disk"
}

fn device_table<'a>(entries: &[Entry<'a>]) -> Table<'a> {
    let rows = entries.iter().map(device_row);
    Table::new(rows, COLUMN_WIDTHS)
        .header(Row::new(HEADER).bold())
        .row_highlight_style(Style::new().reversed())
}

fn device_row<'a>(entry: &Entry<'a>) -> Row<'a> {
    let device = entry.device;
    let mut cells = name_cells(entry);
    cells.push(right_aligned(human_size(device.size)));
    cells.extend(usage_cells(device));

    let row = Row::new(cells);
    if is_disk(device) { row.bold() } else { row }
}

fn name_cells<'a>(entry: &Entry<'a>) -> Vec<Cell<'a>> {
    let device = entry.device;
    let name = format!("{}{}", entry.branch, device.name);
    if let Some(fstype) = &device.fstype {
        return vec![Cell::new(name), Cell::new(fstype.as_str())];
    }

    let model = device.model.as_deref().unwrap_or_default();
    let name_and_model = format!("{name}  {model}");
    vec![Cell::new(name_and_model).column_span(2)]
}

fn usage_cells(device: &Device) -> Vec<Cell<'static>> {
    match usage_state(device) {
        UsageState::Known(usage) => vec![
            right_aligned(human_size(usage.used)),
            percent_cell(usage),
            Cell::new(short_mountpoints(device)),
        ],
        UsageState::SumOfPartitions(used) => {
            let used = human_size(used);
            let text = format!("{used:>10} in mounted partitions");
            vec![Cell::new(text).column_span(3)]
        }
        UsageState::NoAccess => vec![
            right_aligned("no access"),
            Cell::new(""),
            Cell::new(short_mountpoints(device)),
        ],
        UsageState::Unknown => vec![right_aligned("unknown")],
        UsageState::ShownOnChildren => Vec::new(),
    }
}

fn percent_cell(usage: Usage) -> Cell<'static> {
    let Some(percent) = disks::used_percent(usage.used, usage.available) else {
        return Cell::new("");
    };
    let cell = Cell::new(percent_bar(percent));
    if percent >= LOW_SPACE_PERCENT {
        return cell.red();
    }
    cell
}

fn short_mountpoints(device: &Device) -> String {
    let shortest = device
        .mountpoints
        .iter()
        .min_by_key(|mountpoint| mountpoint.as_os_str().len());
    let Some(shortest) = shortest else {
        return String::new();
    };

    let others = device.mountpoints.len() - 1;
    match others {
        0 => shortest.display().to_string(),
        _ => format!("{} +{others}", shortest.display()),
    }
}

fn draw_details(frame: &mut Frame, area: Rect, entries: &[Entry], selected: Option<usize>) {
    let selected_entry = selected.and_then(|index| entries.get(index));
    let Some(entry) = selected_entry else {
        return;
    };
    let lines = details_lines(entry.device);
    let details = Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .block(Block::new().borders(Borders::TOP));
    frame.render_widget(details, area);
}

fn details_lines(device: &Device) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(identity_text(device)).bold(),
        Line::from(usage_text(device)),
    ];
    if !device.mountpoints.is_empty() {
        lines.push(Line::from(mountpoints_text(device)));
    }
    lines
}

fn identity_text(device: &Device) -> String {
    let mut text = device.path.display().to_string();
    if let Some(model) = &device.model {
        text += &format!("  model: {model}");
    }
    if let Some(label) = &device.label {
        text += &format!("  label: {label}");
    }
    text
}

fn usage_text(device: &Device) -> String {
    match usage_state(device) {
        UsageState::Known(usage) => {
            let used = human_size(usage.used);
            let available = human_size(usage.available);
            let total = human_size(usage.total);
            format!("{used} used, {available} free of {total}")
        }
        UsageState::SumOfPartitions(used) => {
            let used = human_size(used);
            format!("{used} used in mounted partitions; unmounted ones are not included")
        }
        UsageState::NoAccess => "Mounted, but you have no access to its usage".to_owned(),
        UsageState::ShownOnChildren => "Usage is shown on the devices inside it".to_owned(),
        UsageState::Unknown => "Usage unknown".to_owned(),
    }
}

fn mountpoints_text(device: &Device) -> String {
    let mut mountpoints = Vec::new();
    for mountpoint in &device.mountpoints {
        mountpoints.push(mountpoint.display().to_string());
    }
    mountpoints.sort();
    format!("Mounted on: {}", mountpoints.join("  "))
}

fn help_line(can_open: bool) -> Line<'static> {
    let open_help = if can_open { "enter open   " } else { "" };
    Line::from(format!("↑↓ move   {open_help}a apps   r refresh   q quit")).dim()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::widgets::test_support;
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn device(name: &str, kind: &str, size: u64) -> Device {
        Device {
            name: name.to_owned(),
            path: PathBuf::from(format!("/dev/{name}")),
            kind: kind.to_owned(),
            size,
            fstype: None,
            label: None,
            model: None,
            mountpoints: Vec::new(),
            children: Vec::new(),
            usage: None,
            no_access: false,
        }
    }

    fn partition(name: &str, fstype: &str) -> Device {
        Device {
            fstype: Some(fstype.to_owned()),
            ..device(name, "part", 100 * GIB)
        }
    }

    fn mounted(name: &str, used: u64, mountpoints: &[&str]) -> Device {
        let usage = Usage {
            total: 100 * GIB,
            used,
            available: 100 * GIB - used,
        };
        Device {
            usage: Some(usage),
            mountpoints: mountpoints.iter().map(PathBuf::from).collect(),
            ..partition(name, "btrfs")
        }
    }

    fn sample_disk() -> Device {
        let luks = Device {
            children: vec![mounted("root", 25 * GIB, &["/home", "/", "/var/log"])],
            ..partition("sda2", "crypto_LUKS")
        };
        let private = Device {
            no_access: true,
            mountpoints: vec![PathBuf::from("/private")],
            ..partition("sda3", "ext4")
        };
        Device {
            model: Some("ACME SSD".to_owned()),
            children: vec![partition("sda1", "ntfs"), luks, private],
            ..device("sda", "disk", 400 * GIB)
        }
    }

    fn render(screen: &mut DisksScreen) -> Vec<String> {
        render_with_height(screen, 24)
    }

    fn render_with_height(screen: &mut DisksScreen, height: u16) -> Vec<String> {
        test_support::render(height, |frame| screen.draw(frame))
    }

    #[test]
    fn tree_branches_follow_the_nesting() {
        let disks = [sample_disk()];
        let entries = flatten(&disks);
        let mut names = Vec::new();
        for entry in &entries {
            names.push(format!("{}{}", entry.branch, entry.device.name));
        }
        assert_eq!(names, ["sda", "├ sda1", "├ sda2", "│ └ root", "└ sda3"]);
    }

    #[test]
    fn table_fits_in_80_columns() {
        let mut screen = DisksScreen::new(Ok(vec![sample_disk()]));
        let lines = render(&mut screen);
        let expected = [
            "Device             Filesystem        Size       Used Use%          Mounted on",
            "sda  ACME SSD                   400.0 GiB   25.0 GiB in mounted partitions",
            "├ sda1             ntfs         100.0 GiB    unknown",
            "├ sda2             crypto_LUKS  100.0 GiB",
            "│ └ root           btrfs        100.0 GiB   25.0 GiB ██░░░░░░  25% / +2",
            "└ sda3             ext4         100.0 GiB  no access               /private",
        ];
        assert_eq!(lines[..6], expected);
    }

    #[test]
    fn details_show_every_mountpoint_of_the_selected_device() {
        let mut screen = DisksScreen::new(Ok(vec![sample_disk()]));
        screen.table.select(Some(3));
        let lines = render(&mut screen);
        assert_eq!(lines[19], "/dev/root");
        assert_eq!(lines[20], "25.0 GiB used, 75.0 GiB free of 100.0 GiB");
        assert_eq!(lines[21], "Mounted on: /  /home  /var/log");
    }

    #[test]
    fn moving_past_the_end_keeps_the_last_device_selected() {
        let mut screen = DisksScreen::new(Ok(vec![sample_disk()]));
        for _ in 0..20 {
            screen.handle_key(KeyCode::Down);
        }
        let lines = render(&mut screen);
        assert_eq!(lines[19], "/dev/sda3");
    }

    #[test]
    fn selection_scrolls_on_a_short_terminal() {
        let mut screen = DisksScreen::new(Ok(vec![sample_disk()]));
        screen.table.select(Some(4));
        let lines = render_with_height(&mut screen, 9);
        assert!(lines[2].starts_with("└ sda3"));
    }

    #[test]
    fn disk_with_nothing_mounted_has_unknown_usage() {
        let disk = Device {
            children: vec![partition("sdb1", "ntfs")],
            ..device("sdb", "disk", 100 * GIB)
        };
        let mut screen = DisksScreen::new(Ok(vec![disk]));
        let lines = render(&mut screen);
        assert!(lines[1].ends_with("unknown"));
    }

    #[test]
    fn only_mounted_devices_can_be_opened() {
        let mut screen = DisksScreen::new(Ok(vec![sample_disk()]));
        assert!(screen.selected_mounted_device().is_none());
        assert_eq!(
            render(&mut screen)[23],
            "↑↓ move   a apps   r refresh   q quit"
        );

        screen.table.select(Some(3));
        let device = screen.selected_mounted_device().unwrap();
        assert_eq!(device.name, "root");
        assert_eq!(
            render(&mut screen)[23],
            "↑↓ move   enter open   a apps   r refresh   q quit"
        );
    }

    #[test]
    fn low_space_is_red() {
        let almost_full = mounted("sda1", 95 * GIB, &["/"]);
        let half_full = mounted("sda2", 50 * GIB, &["/home"]);
        let red_cell = percent_cell(almost_full.usage.unwrap());
        let normal_cell = percent_cell(half_full.usage.unwrap());
        assert_eq!(red_cell, Cell::new("████████  95%").red());
        assert_eq!(normal_cell, Cell::new("████░░░░  50%"));
    }

    #[test]
    fn error_is_shown_on_the_screen() {
        let mut screen = DisksScreen::new(Err(DisksError::NotInstalled));
        let lines = render(&mut screen);
        assert_eq!(
            lines[0],
            "Could not list the disks: lsblk was not found; install util-linux"
        );
    }

    #[test]
    fn empty_list_is_explained() {
        let mut screen = DisksScreen::new(Ok(Vec::new()));
        let lines = render(&mut screen);
        assert_eq!(lines[0], "No disks found.");
    }
}
