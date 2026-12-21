use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Instant;

use inventux_core::disks::Device;
use inventux_core::scan::{self, Entry, EntryKind, Folder, Progress, Scan, ScanError};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState, Wrap};

use super::widgets::{draw_message, percent_bar, right_aligned};
use crate::format::human_size;

const HEADER: [&str; 3] = ["      Size", "Share", "Name"];
const COLUMN_WIDTHS: [Constraint; 3] = [
    Constraint::Length(10),
    Constraint::Length(13),
    Constraint::Fill(1),
];
const SCANNING_HELP: &str = "esc cancel   q quit";
const BROWSING_HELP: &str = "↑↓ move   enter open   esc back   r rescan   q quit";
const FAILED_HELP: &str = "esc back   r rescan   q quit";

pub struct FoldersScreen {
    device: PathBuf,
    mountpoints: Vec<PathBuf>,
    state: State,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Stay,
    BackToDisks,
}

enum State {
    Scanning(RunningScan),
    Browsing(Browser),
    Failed(String),
}

struct RunningScan {
    progress: Arc<Progress>,
    started: Instant,
    result: Receiver<Result<Scan, ScanError>>,
}

struct Browser {
    scan: Scan,
    trail: Vec<usize>,
    table: TableState,
}

impl FoldersScreen {
    pub fn open(device: &Device) -> Self {
        let mountpoints = device.mountpoints.clone();
        let state = State::Scanning(RunningScan::start(mountpoints.clone()));
        Self {
            device: device.path.clone(),
            mountpoints,
            state,
        }
    }

    pub fn is_scanning(&self) -> bool {
        matches!(self.state, State::Scanning(_))
    }

    pub fn update(&mut self) {
        let State::Scanning(running) = &self.state else {
            return;
        };
        self.state = match running.result.try_recv() {
            Ok(Ok(scan)) => State::Browsing(Browser::new(scan)),
            Ok(Err(error)) => State::Failed(error.to_string()),
            Err(TryRecvError::Disconnected) => State::Failed("it stopped unexpectedly".to_owned()),
            Err(TryRecvError::Empty) => return,
        };
    }

    pub fn handle_key(&mut self, key: KeyCode) -> Next {
        if key == KeyCode::Char('r') {
            self.rescan();
            return Next::Stay;
        }

        let is_back = matches!(key, KeyCode::Esc | KeyCode::Left);
        match &mut self.state {
            State::Scanning(running) if is_back => {
                running.progress.cancel();
                Next::BackToDisks
            }
            State::Browsing(browser) if is_back => browser.go_back(),
            State::Failed(_) if is_back => Next::BackToDisks,
            State::Browsing(browser) => {
                browser.handle_key(key);
                Next::Stay
            }
            _ => Next::Stay,
        }
    }

    fn rescan(&mut self) {
        if self.is_scanning() {
            return;
        }
        let running = RunningScan::start(self.mountpoints.clone());
        self.state = State::Scanning(running);
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let areas = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]);
        let [main_area, help_area] = frame.area().layout(&areas);

        let help = match &mut self.state {
            State::Scanning(running) => {
                let message = running.message(&self.device);
                draw_message(frame, main_area, &message);
                SCANNING_HELP
            }
            State::Browsing(browser) => {
                browser.draw(frame, main_area, &self.device);
                BROWSING_HELP
            }
            State::Failed(reason) => {
                let message = format!("Could not scan {}: {reason}", self.device.display());
                draw_message(frame, main_area, &message);
                FAILED_HELP
            }
        };
        frame.render_widget(Line::from(help).dim(), help_area);
    }
}

impl RunningScan {
    fn start(mountpoints: Vec<PathBuf>) -> Self {
        let progress = Arc::new(Progress::default());
        let (sender, result) = mpsc::channel();

        let thread_progress = Arc::clone(&progress);
        thread::spawn(move || {
            let scan = scan::scan(&mountpoints, &thread_progress);
            let _ = sender.send(scan);
        });
        Self {
            progress,
            started: Instant::now(),
            result,
        }
    }

    fn message(&self, device: &Path) -> String {
        let device = device.display();
        let items = self.progress.items();
        let seconds = self.started.elapsed().as_secs();
        format!("Scanning {device}\n{items} items, {seconds} s")
    }
}

impl Browser {
    fn new(scan: Scan) -> Self {
        Self {
            scan,
            trail: Vec::new(),
            table: TableState::new().with_selected(0),
        }
    }

    fn handle_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Down | KeyCode::Char('j') => self.table.select_next(),
            KeyCode::Up | KeyCode::Char('k') => self.table.select_previous(),
            KeyCode::Enter | KeyCode::Right => self.open_selected(),
            _ => {}
        }
    }

    fn open_selected(&mut self) {
        let Some(index) = self.table.selected() else {
            return;
        };
        let (_, current) = self.current();
        let selected = child_at(current, index);
        let is_folder = selected.is_some_and(|entry| as_folder(entry).is_some());
        if is_folder {
            self.trail.push(index);
            self.table = TableState::new().with_selected(0);
        }
    }

    fn go_back(&mut self) -> Next {
        let Some(index) = self.trail.pop() else {
            return Next::BackToDisks;
        };
        self.table = TableState::new().with_selected(index);
        Next::Stay
    }

    fn current(&self) -> (PathBuf, &Entry) {
        let mut entry = &self.scan.root;
        let mut path = PathBuf::from(&entry.name);
        for index in &self.trail {
            let Some(child) = child_at(entry, *index) else {
                break;
            };
            path.push(&child.name);
            entry = child;
        }
        (path, entry)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, device: &Path) {
        let areas = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(6),
        ]);
        let [title_area, table_area, notes_area] = area.layout(&areas);

        let mut table_state = self.table;
        let (path, current) = self.current();
        frame.render_widget(title_line(&path, current, device), title_area);
        match as_folder(current) {
            Some(folder) if folder.entries.is_empty() => {
                draw_message(frame, table_area, "This folder is empty.");
            }
            Some(folder) => {
                let table = entries_table(folder, current.size);
                frame.render_stateful_widget(table, table_area, &mut table_state);
            }
            None => draw_message(frame, table_area, unread_message(&current.kind)),
        }

        let selected = table_state
            .selected()
            .and_then(|index| child_at(current, index));
        let mut lines = Vec::new();
        lines.extend(selected.map(|entry| selected_line(&path, entry)));
        lines.extend(note_lines(&self.scan, current));
        let notes = Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(Block::new().borders(Borders::TOP));
        frame.render_widget(notes, notes_area);

        self.table = table_state;
    }
}

fn as_folder(entry: &Entry) -> Option<&Folder> {
    match &entry.kind {
        EntryKind::Folder(folder) => Some(folder),
        _ => None,
    }
}

fn child_at(entry: &Entry, index: usize) -> Option<&Entry> {
    as_folder(entry)?.entries.get(index)
}

fn title_line(path: &Path, current: &Entry, device: &Path) -> Line<'static> {
    let is_mount_list = path.as_os_str().is_empty();
    let place = if is_mount_list { device } else { path };
    let title = format!("{}  {}", human_size(current.size), place.display());
    Line::from(title).bold()
}

fn entries_table(folder: &Folder, total: u64) -> Table<'_> {
    let rows = folder.entries.iter().map(|entry| entry_row(entry, total));
    Table::new(rows, COLUMN_WIDTHS)
        .header(Row::new(HEADER).bold())
        .row_highlight_style(Style::new().reversed())
}

fn entry_row(entry: &Entry, total: u64) -> Row<'static> {
    let name = Cell::new(entry_name(entry));
    if let Some(label) = unread_label(&entry.kind) {
        let label = format!("{label:>10}");
        return Row::new([Cell::new(label).column_span(2), name]);
    }
    let size = right_aligned(human_size(entry.size));
    let share = Cell::new(percent_bar(share_percent(entry.size, total)));
    Row::new([size, share, name])
}

fn entry_name(entry: &Entry) -> String {
    let name = entry.name.display();
    match entry.kind {
        EntryKind::File => name.to_string(),
        EntryKind::SmallFiles { count: 1 } => "1 small file".to_owned(),
        EntryKind::SmallFiles { count } => format!("{count} small files"),
        _ if entry.name == "/" => name.to_string(),
        EntryKind::NoAccess => name.to_string(),
        _ => format!("{name}/"),
    }
}

fn unread_label(kind: &EntryKind) -> Option<&'static str> {
    match kind {
        EntryKind::NoAccess => Some("no access"),
        EntryKind::MountPoint => Some("other mount"),
        EntryKind::Snapshots => Some("snapshots, skipped"),
        _ => None,
    }
}

fn unread_message(kind: &EntryKind) -> &'static str {
    match kind {
        EntryKind::NoAccess => "You have no access to this partition.",
        EntryKind::Snapshots => "This partition only has snapshots, which are skipped.",
        _ => "There is nothing to show here.",
    }
}

fn share_percent(size: u64, total: u64) -> u64 {
    if total == 0 {
        return 0;
    }
    let share = size as f64 / total as f64;
    (share * 100.0).round() as u64
}

fn selected_line(parent: &Path, entry: &Entry) -> Line<'static> {
    let text = match entry.kind {
        EntryKind::SmallFiles { .. } => {
            let limit = human_size(scan::SMALL_FILE_LIMIT);
            format!("Files smaller than {limit}, shown together")
        }
        _ => parent.join(&entry.name).display().to_string(),
    };
    Line::from(text).bold()
}

fn note_lines(scan: &Scan, current: &Entry) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let no_access = as_folder(current).map_or(0, |folder| folder.no_access);
    if no_access > 0 {
        let text = format!("Items with no access here: {no_access}; the real size may be larger");
        lines.push(Line::from(text));
    }
    if scan.is_btrfs {
        lines.push(Line::from(
            "Approximate on btrfs, due to compression, reflinks and snapshots",
        ));
    }
    if let Some(first) = scan.skipped_snapshots.first() {
        let others = scan.skipped_snapshots.len() - 1;
        let more = match others {
            0 => String::new(),
            _ => format!(" +{others}"),
        };
        let text = format!("Skipped snapshot folders: {}{more}", first.display());
        lines.push(Line::from(text));
    }
    lines
}

#[cfg(test)]
pub mod tests {
    use std::ffi::OsString;
    use std::sync::mpsc::Sender;

    use super::super::widgets::test_support;
    use super::*;

    const MIB: u64 = 1024 * 1024;

    pub fn scanning_screen() -> (
        FoldersScreen,
        Sender<Result<Scan, ScanError>>,
        Arc<Progress>,
    ) {
        let progress = Arc::new(Progress::default());
        let (sender, result) = mpsc::channel();
        let running = RunningScan {
            progress: Arc::clone(&progress),
            started: Instant::now(),
            result,
        };
        let screen = FoldersScreen {
            device: PathBuf::from("/dev/sda1"),
            mountpoints: Vec::new(),
            state: State::Scanning(running),
        };
        (screen, sender, progress)
    }

    fn finished_screen(result: Result<Scan, ScanError>) -> FoldersScreen {
        let (mut screen, sender, _) = scanning_screen();
        sender.send(result).unwrap();
        screen.update();
        screen
    }

    fn browsing_screen(root: Entry) -> FoldersScreen {
        finished_screen(Ok(Scan {
            root,
            is_btrfs: false,
            skipped_snapshots: Vec::new(),
        }))
    }

    fn entry(name: &str, size: u64, kind: EntryKind) -> Entry {
        Entry {
            name: OsString::from(name),
            size,
            kind,
        }
    }

    fn folder(name: &str, size: u64, entries: Vec<Entry>) -> Entry {
        let folder = Folder {
            entries,
            no_access: 0,
        };
        entry(name, size, EntryKind::Folder(folder))
    }

    fn sample_home() -> Entry {
        let videos = folder(
            "videos",
            60 * MIB,
            vec![entry("trip.mp4", 60 * MIB, EntryKind::File)],
        );
        let entries = vec![
            videos,
            entry("disk.img", 30 * MIB, EntryKind::File),
            entry("", 10 * MIB, EntryKind::SmallFiles { count: 412 }),
            entry(".snapshots", 0, EntryKind::Snapshots),
            entry("private", 0, EntryKind::NoAccess),
            entry("usb", 0, EntryKind::MountPoint),
        ];
        let folder = Folder {
            entries,
            no_access: 1,
        };
        entry("/home", 100 * MIB, EntryKind::Folder(folder))
    }

    fn render(screen: &mut FoldersScreen) -> Vec<String> {
        test_support::render(24, |frame| screen.draw(frame))
    }

    #[test]
    fn progress_is_shown_while_scanning() {
        let (mut screen, _sender, _) = scanning_screen();
        screen.update();
        assert!(screen.is_scanning());

        let lines = render(&mut screen);
        assert_eq!(lines[0], "Scanning /dev/sda1");
        assert_eq!(lines[1], "0 items, 0 s");
        assert_eq!(lines[23], SCANNING_HELP);
    }

    #[test]
    fn esc_cancels_a_running_scan() {
        let (mut screen, _sender, progress) = scanning_screen();
        assert_eq!(screen.handle_key(KeyCode::Esc), Next::BackToDisks);
        assert!(progress.is_cancelled());
    }

    #[test]
    fn table_fits_in_80_columns() {
        let mut screen = browsing_screen(sample_home());
        let lines = render(&mut screen);
        let expected = [
            "100.0 MiB  /home",
            "      Size Share         Name",
            "  60.0 MiB █████░░░  60% videos/",
            "  30.0 MiB ██░░░░░░  30% disk.img",
            "  10.0 MiB █░░░░░░░  10% 412 small files",
            "snapshots, skipped       .snapshots/",
            " no access               private",
            "other mount              usb/",
        ];
        assert_eq!(lines[..8], expected);
        assert_eq!(lines[23], BROWSING_HELP);
    }

    #[test]
    fn notes_explain_what_is_missing() {
        let mut screen = finished_screen(Ok(Scan {
            root: sample_home(),
            is_btrfs: true,
            skipped_snapshots: vec!["/home/.snapshots".into(), "/.snapshots".into()],
        }));
        let lines = render(&mut screen);
        let expected = [
            "/home/videos",
            "Items with no access here: 1; the real size may be larger",
            "Approximate on btrfs, due to compression, reflinks and snapshots",
            "Skipped snapshot folders: /home/.snapshots +1",
        ];
        assert_eq!(lines[18..22], expected);
    }

    #[test]
    fn long_paths_do_not_hide_the_size_or_the_notes() {
        let long_name = "a".repeat(120);
        let inner = entry(&long_name, 2 * MIB, EntryKind::File);
        let folder = Folder {
            entries: vec![inner],
            no_access: 1,
        };
        let root_name = format!("/{}", "b".repeat(30));
        let mut screen = finished_screen(Ok(Scan {
            root: entry(&root_name, 2 * MIB, EntryKind::Folder(folder)),
            is_btrfs: true,
            skipped_snapshots: vec!["/.snapshots".into()],
        }));

        let lines = render(&mut screen);
        assert!(lines[0].starts_with("2.0 MiB  /bbb"));
        assert!(lines[19].ends_with("aaa"));
        assert_eq!(lines[22], "Skipped snapshot folders: /.snapshots");
    }

    #[test]
    fn enters_a_folder_and_goes_back_to_the_same_row() {
        let pictures = folder("pictures", 30 * MIB, Vec::new());
        let videos = folder(
            "videos",
            20 * MIB,
            vec![entry("trip.mp4", 20 * MIB, EntryKind::File)],
        );
        let root = folder("/home", 50 * MIB, vec![pictures, videos]);
        let mut screen = browsing_screen(root);

        screen.handle_key(KeyCode::Down);
        screen.handle_key(KeyCode::Enter);
        let lines = render(&mut screen);
        assert_eq!(lines[0], "20.0 MiB  /home/videos");
        assert_eq!(lines[2], "  20.0 MiB ████████ 100% trip.mp4");
        assert_eq!(lines[18], "/home/videos/trip.mp4");

        assert_eq!(screen.handle_key(KeyCode::Esc), Next::Stay);
        let lines = render(&mut screen);
        assert_eq!(lines[0], "50.0 MiB  /home");
        assert_eq!(lines[18], "/home/videos");
        assert_eq!(screen.handle_key(KeyCode::Esc), Next::BackToDisks);
    }

    #[test]
    fn only_folders_can_be_entered() {
        let mut screen = browsing_screen(sample_home());
        for _ in 0..5 {
            screen.handle_key(KeyCode::Down);
            screen.handle_key(KeyCode::Enter);
            let lines = render(&mut screen);
            assert_eq!(lines[0], "100.0 MiB  /home");
        }
    }

    #[test]
    fn mount_points_of_a_partition_are_listed_under_the_device() {
        let system = folder("/", 40 * MIB, Vec::new());
        let root = folder("", 140 * MIB, vec![sample_home(), system]);
        let mut screen = browsing_screen(root);

        let lines = render(&mut screen);
        assert_eq!(lines[0], "140.0 MiB  /dev/sda1");
        assert_eq!(lines[2], " 100.0 MiB ██████░░  71% /home/");
        assert_eq!(lines[3], "  40.0 MiB ██░░░░░░  29% /");

        screen.handle_key(KeyCode::Enter);
        screen.handle_key(KeyCode::Enter);
        let lines = render(&mut screen);
        assert_eq!(lines[0], "60.0 MiB  /home/videos");
    }

    #[test]
    fn empty_folder_is_explained() {
        let mut screen = browsing_screen(folder("/home", 0, Vec::new()));
        let lines = render(&mut screen);
        assert_eq!(lines[1], "This folder is empty.");
    }

    #[test]
    fn partition_without_access_is_explained() {
        let mut screen = browsing_screen(entry("/boot", 0, EntryKind::NoAccess));
        let lines = render(&mut screen);
        assert_eq!(lines[1], "You have no access to this partition.");
        assert_eq!(screen.handle_key(KeyCode::Esc), Next::BackToDisks);
    }

    #[test]
    fn scan_error_is_shown() {
        let mut screen = finished_screen(Err(ScanError::NotMounted));
        let lines = render(&mut screen);
        assert_eq!(
            lines[0],
            "Could not scan /dev/sda1: the partition is not mounted anymore"
        );
        assert_eq!(screen.handle_key(KeyCode::Esc), Next::BackToDisks);
    }

    #[test]
    fn scan_that_stops_without_a_result_is_an_error() {
        let (mut screen, sender, _) = scanning_screen();
        drop(sender);
        screen.update();
        let lines = render(&mut screen);
        assert_eq!(
            lines[0],
            "Could not scan /dev/sda1: it stopped unexpectedly"
        );
    }

    #[test]
    fn share_is_rounded_and_never_divides_by_zero() {
        assert_eq!(share_percent(1, 3), 33);
        assert_eq!(share_percent(2, 3), 67);
        assert_eq!(share_percent(0, 0), 0);
    }
}
