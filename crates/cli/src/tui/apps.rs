use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use inventux_core::apps::{self, Inventory, Package, ProviderState, Report, SortBy, Source};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState, Wrap};

use super::Next;
use super::widgets::{draw_message, right_aligned};
use crate::format::human_size;

const HEADER: [&str; 4] = ["      Size", "Name", "Version", "Source"];
const COLUMN_WIDTHS: [Constraint; 4] = [
    Constraint::Length(10),
    Constraint::Fill(1),
    Constraint::Length(18),
    Constraint::Length(16),
];
const DETAILS_HEIGHT: u16 = 6;
const UNKNOWN: &str = "unknown";
const LOADING_MESSAGE: &str = "Listing installed apps…";
const LOADING_HELP: &str = "esc back   q quit";
const FAILED_MESSAGE: &str = "Could not list the installed apps: it stopped unexpectedly";
const FAILED_HELP: &str = "esc back   r reload   q quit";
const PACMAN_SIZE_NOTE: &str =
    "Size recorded by pacman at install; files created later are not counted";
const FLATPAK_SIZE_NOTE: &str =
    "Size reported by Flatpak, rounded; shared runtimes are not counted";

pub struct AppsScreen {
    list: fn() -> Inventory,
    state: State,
    view: View,
}

enum State {
    Loading(Receiver<Inventory>),
    Ready(Inventory),
    Failed,
}

struct View {
    sort_by: SortBy,
    show_all: bool,
    table: TableState,
}

impl AppsScreen {
    pub fn open(list: fn() -> Inventory) -> Self {
        Self {
            list,
            state: State::Loading(start_loading(list)),
            view: View::new(),
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.state, State::Loading(_))
    }

    pub fn update(&mut self) {
        let State::Loading(result) = &self.state else {
            return;
        };
        self.state = match result.try_recv() {
            Ok(mut inventory) => {
                apps::sort(&mut inventory.packages, self.view.sort_by);
                State::Ready(inventory)
            }
            Err(TryRecvError::Disconnected) => State::Failed,
            Err(TryRecvError::Empty) => return,
        };
    }

    pub fn handle_key(&mut self, key: KeyCode) -> Next {
        if matches!(key, KeyCode::Esc | KeyCode::Left) {
            return Next::BackToDisks;
        }
        if key == KeyCode::Char('r') {
            self.reload();
            return Next::Stay;
        }
        if let State::Ready(inventory) = &mut self.state {
            self.view.handle_key(key, inventory);
        }
        Next::Stay
    }

    fn reload(&mut self) {
        if self.is_loading() {
            return;
        }
        self.state = State::Loading(start_loading(self.list));
        self.view.table.select_first();
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let areas = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]);
        let [main_area, help_area] = frame.area().layout(&areas);

        let help = match &self.state {
            State::Loading(_) => {
                draw_message(frame, main_area, LOADING_MESSAGE);
                LOADING_HELP.to_owned()
            }
            State::Ready(inventory) => {
                self.view.draw(frame, main_area, inventory);
                self.view.help()
            }
            State::Failed => {
                draw_message(frame, main_area, FAILED_MESSAGE);
                FAILED_HELP.to_owned()
            }
        };
        frame.render_widget(Line::from(help).dim(), help_area);
    }
}

fn start_loading(list: fn() -> Inventory) -> Receiver<Inventory> {
    let (sender, result) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(list());
    });
    result
}

impl View {
    fn new() -> Self {
        Self {
            sort_by: SortBy::Size,
            show_all: false,
            table: TableState::new().with_selected(0),
        }
    }

    fn handle_key(&mut self, key: KeyCode, inventory: &mut Inventory) {
        match key {
            KeyCode::Down | KeyCode::Char('j') => self.table.select_next(),
            KeyCode::Up | KeyCode::Char('k') => self.table.select_previous(),
            KeyCode::Char('s') => self.toggle_sort(inventory),
            KeyCode::Char('p') => self.toggle_all_packages(),
            _ => {}
        }
    }

    fn toggle_sort(&mut self, inventory: &mut Inventory) {
        self.sort_by = match self.sort_by {
            SortBy::Size => SortBy::Name,
            SortBy::Name => SortBy::Size,
        };
        apps::sort(&mut inventory.packages, self.sort_by);
        self.table.select_first();
    }

    fn toggle_all_packages(&mut self) {
        self.show_all = !self.show_all;
        self.table.select_first();
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, inventory: &Inventory) {
        let areas = Layout::vertical([
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(DETAILS_HEIGHT),
        ]);
        let [title_area, table_area, details_area] = area.layout(&areas);

        let packages = shown_packages(&inventory.packages, self.show_all);
        frame.render_widget(self.title_line(&packages), title_area);
        if packages.is_empty() {
            draw_message(frame, table_area, &empty_message(inventory));
        } else {
            let table = package_table(&packages);
            frame.render_stateful_widget(table, table_area, &mut self.table);
        }

        let selected = self.table.selected().and_then(|index| packages.get(index));
        let mut lines = Vec::new();
        if let Some(package) = selected {
            lines.extend(details_lines(package));
        }
        lines.extend(note_lines(&inventory.reports));
        let details = Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(Block::new().borders(Borders::TOP));
        frame.render_widget(details, details_area);
    }

    fn title_line(&self, packages: &[&Package]) -> Line<'static> {
        let noun = if self.show_all { "package" } else { "app" };
        let count = counted(packages.len(), noun);
        let total = human_size(packages.iter().filter_map(|package| package.size).sum());
        let order = match self.sort_by {
            SortBy::Size => "size",
            SortBy::Name => "name",
        };

        let mut title = format!("{count}  {total}  sorted by {order}");
        let without_size = packages.iter().filter(|package| package.size.is_none());
        let without_size = without_size.count();
        if without_size > 0 {
            title += &format!("  ({without_size} without size)");
        }
        Line::from(title).bold()
    }

    fn help(&self) -> String {
        let sort = match self.sort_by {
            SortBy::Size => "s sort by name",
            SortBy::Name => "s sort by size",
        };
        let filter = if self.show_all {
            "p apps only"
        } else {
            "p all packages"
        };
        format!("↑↓ move   {sort}   {filter}   r reload   esc back   q quit")
    }
}

fn shown_packages(packages: &[Package], show_all: bool) -> Vec<&Package> {
    let shown = packages.iter();
    let shown = shown.filter(|package| show_all || package.has_launcher);
    shown.collect()
}

fn counted(count: usize, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}

fn empty_message(inventory: &Inventory) -> String {
    if !inventory.packages.is_empty() {
        return "No apps with a launcher found. Press p to show all packages.".to_owned();
    }

    let reports = &inventory.reports;
    let none_installed = reports
        .iter()
        .all(|report| matches!(report.state, ProviderState::NotInstalled));
    if !none_installed {
        return "No packages found.".to_owned();
    }
    let providers: Vec<&str> = reports.iter().map(|report| report.provider).collect();
    let providers = providers.join(", ");
    format!("No supported package manager found ({providers}).")
}

fn package_table<'a>(packages: &[&'a Package]) -> Table<'a> {
    let rows = packages.iter().map(|package| package_row(package));
    Table::new(rows, COLUMN_WIDTHS)
        .header(Row::new(HEADER).bold())
        .row_highlight_style(Style::new().reversed())
}

fn package_row(package: &Package) -> Row<'_> {
    let size = package.size.map_or(UNKNOWN.to_owned(), human_size);
    let version = package.version.as_deref().unwrap_or(UNKNOWN);
    Row::new([
        right_aligned(size),
        Cell::new(package.name.as_str()),
        Cell::new(version),
        Cell::new(source_label(&package.source)),
    ])
}

fn source_label(source: &Source) -> String {
    match source {
        Source::Pacman => "pacman".to_owned(),
        Source::Flatpak { installation } => format!("flatpak ({installation})"),
    }
}

fn details_lines(package: &Package) -> [Line<'static>; 2] {
    let size_note = match package.source {
        Source::Pacman => PACMAN_SIZE_NOTE,
        Source::Flatpak { .. } => FLATPAK_SIZE_NOTE,
    };
    [
        Line::from(identity_text(package)).bold(),
        Line::from(size_note),
    ]
}

fn identity_text(package: &Package) -> String {
    let mut text = package.name.clone();
    if let Some(id) = &package.id {
        text += &format!("  {id}");
    }
    let version = package.version.as_deref().unwrap_or(UNKNOWN);
    text + &format!("  version {version}")
}

fn note_lines(reports: &[Report]) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(sources_text(reports))];
    for report in reports {
        match &report.state {
            ProviderState::Failed(error) => {
                let text = format!("Could not read {}: {error}", report.provider);
                lines.push(Line::from(text));
            }
            ProviderState::Listed { no_access } if !no_access.is_empty() => {
                let others = match no_access.len() - 1 {
                    0 => String::new(),
                    others => format!(" +{others}"),
                };
                let first = no_access[0].display();
                let text = format!("No access to {first}{others}; some apps may be missing");
                lines.push(Line::from(text));
            }
            _ => {}
        }
    }
    lines
}

fn sources_text(reports: &[Report]) -> String {
    let mut sources = Vec::new();
    for report in reports {
        let provider = report.provider;
        let source = match report.state {
            ProviderState::Listed { .. } => provider.to_owned(),
            ProviderState::NotInstalled => format!("{provider} (not installed)"),
            ProviderState::Failed(_) => format!("{provider} (failed)"),
        };
        sources.push(source);
    }
    format!("Sources: {}", sources.join(", "))
}

#[cfg(test)]
pub mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;

    use inventux_core::apps::ProviderError;

    use super::super::widgets::test_support;
    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn empty_inventory() -> Inventory {
        Inventory::default()
    }

    pub fn loading_screen() -> (AppsScreen, Sender<Inventory>) {
        let (sender, result) = mpsc::channel();
        let screen = AppsScreen {
            list: empty_inventory,
            state: State::Loading(result),
            view: View::new(),
        };
        (screen, sender)
    }

    fn ready_screen(inventory: Inventory) -> AppsScreen {
        let (mut screen, sender) = loading_screen();
        sender.send(inventory).unwrap();
        screen.update();
        screen
    }

    fn pacman(name: &str, version: &str, size: u64, has_launcher: bool) -> Package {
        Package {
            name: name.to_owned(),
            id: None,
            version: Some(version.to_owned()),
            size: Some(size),
            source: Source::Pacman,
            has_launcher,
        }
    }

    fn flatpak(name: &str, id: &str, installation: &str) -> Package {
        Package {
            name: name.to_owned(),
            id: Some(id.to_owned()),
            version: None,
            size: None,
            source: Source::Flatpak {
                installation: installation.to_owned(),
            },
            has_launcher: true,
        }
    }

    fn report(provider: &'static str, state: ProviderState) -> Report {
        Report { provider, state }
    }

    fn listed() -> ProviderState {
        ProviderState::Listed {
            no_access: Vec::new(),
        }
    }

    fn sample_inventory() -> Inventory {
        let gimp = Package {
            version: Some("2.10.38".to_owned()),
            size: Some(400 * MIB),
            ..flatpak("GIMP", "org.gimp.GIMP", "system")
        };
        let packages = vec![
            pacman("glibc", "2.42+r17-1", 50 * MIB, false),
            pacman("firefox", "146.0-1", 250 * MIB, true),
            flatpak("Notes", "org.example.Notes", "user"),
            gimp,
        ];
        Inventory {
            packages,
            reports: vec![report("pacman", listed()), report("Flatpak", listed())],
        }
    }

    fn render(screen: &mut AppsScreen) -> Vec<String> {
        test_support::render(24, |frame| screen.draw(frame))
    }

    #[test]
    fn loading_message_is_shown() {
        let (mut screen, _sender) = loading_screen();
        screen.update();
        assert!(screen.is_loading());

        let lines = render(&mut screen);
        assert_eq!(lines[0], LOADING_MESSAGE);
        assert_eq!(lines[23], LOADING_HELP);
    }

    #[test]
    fn table_fits_in_80_columns() {
        let mut screen = ready_screen(sample_inventory());
        let lines = render(&mut screen);
        let expected = [
            "3 apps  650.0 MiB  sorted by size  (1 without size)",
            "      Size Name                              Version            Source",
            " 400.0 MiB GIMP                              2.10.38            flatpak (system)",
            " 250.0 MiB firefox                           146.0-1            pacman",
            "   unknown Notes                             unknown            flatpak (user)",
        ];
        assert_eq!(lines[..5], expected);
        assert_eq!(
            lines[23],
            "↑↓ move   s sort by name   p all packages   r reload   esc back   q quit"
        );
    }

    #[test]
    fn details_show_the_selected_package_and_the_sources() {
        let mut screen = ready_screen(sample_inventory());
        let lines = render(&mut screen);
        let expected = [
            "GIMP  org.gimp.GIMP  version 2.10.38",
            FLATPAK_SIZE_NOTE,
            "Sources: pacman, Flatpak",
        ];
        assert_eq!(lines[18..21], expected);

        screen.handle_key(KeyCode::Down);
        let lines = render(&mut screen);
        assert_eq!(lines[18], "firefox  version 146.0-1");
        assert_eq!(lines[19], PACMAN_SIZE_NOTE);
    }

    #[test]
    fn p_shows_every_package() {
        let mut screen = ready_screen(sample_inventory());
        screen.handle_key(KeyCode::Char('p'));
        let lines = render(&mut screen);
        assert_eq!(
            lines[0],
            "4 packages  700.0 MiB  sorted by size  (1 without size)"
        );
        assert!(lines[4].contains("glibc"));
        assert!(lines[23].contains("p apps only"));

        screen.handle_key(KeyCode::Char('p'));
        assert!(render(&mut screen)[0].starts_with("3 apps"));
    }

    #[test]
    fn s_sorts_by_name() {
        let mut screen = ready_screen(sample_inventory());
        screen.handle_key(KeyCode::Down);
        screen.handle_key(KeyCode::Char('s'));
        let lines = render(&mut screen);
        assert!(lines[0].ends_with("sorted by name  (1 without size)"));
        assert!(lines[2].contains("firefox"));
        assert!(lines[3].contains("GIMP"));
        assert!(lines[4].contains("Notes"));
        assert_eq!(lines[18], "firefox  version 146.0-1");
        assert!(lines[23].contains("s sort by size"));
    }

    #[test]
    fn missing_providers_are_named() {
        let mut inventory = sample_inventory();
        inventory.reports[1].state = ProviderState::NotInstalled;
        let mut screen = ready_screen(inventory);
        let lines = render(&mut screen);
        assert_eq!(lines[20], "Sources: pacman, Flatpak (not installed)");
    }

    #[test]
    fn failed_provider_is_explained() {
        let mut inventory = sample_inventory();
        let error = ProviderError::Failed {
            program: "flatpak",
            stderr: "error: no installation".to_owned(),
        };
        inventory.reports[1].state = ProviderState::Failed(error);
        let mut screen = ready_screen(inventory);
        let lines = render(&mut screen);
        assert_eq!(lines[20], "Sources: pacman, Flatpak (failed)");
        assert_eq!(
            lines[21],
            "Could not read Flatpak: flatpak failed: error: no installation"
        );
    }

    #[test]
    fn paths_without_access_are_named() {
        let mut inventory = sample_inventory();
        inventory.reports[0].state = ProviderState::Listed {
            no_access: vec![
                PathBuf::from("/usr/share/applications/a.desktop"),
                PathBuf::from("/usr/share/applications/b.desktop"),
            ],
        };
        let mut screen = ready_screen(inventory);
        let lines = render(&mut screen);
        assert_eq!(
            lines[21],
            "No access to /usr/share/applications/a.desktop +1; some apps may be missing"
        );
    }

    #[test]
    fn no_package_manager_is_explained() {
        let reports = vec![
            report("pacman", ProviderState::NotInstalled),
            report("Flatpak", ProviderState::NotInstalled),
        ];
        let mut screen = ready_screen(Inventory {
            packages: Vec::new(),
            reports,
        });
        let lines = render(&mut screen);
        assert_eq!(lines[0], "0 apps  0 B  sorted by size");
        assert_eq!(
            lines[1],
            "No supported package manager found (pacman, Flatpak)."
        );
    }

    #[test]
    fn packages_without_launchers_are_explained() {
        let packages = vec![pacman("glibc", "2.42+r17-1", 50 * MIB, false)];
        let mut screen = ready_screen(Inventory {
            packages,
            reports: vec![report("pacman", listed())],
        });
        let lines = render(&mut screen);
        assert_eq!(
            lines[1],
            "No apps with a launcher found. Press p to show all packages."
        );

        screen.handle_key(KeyCode::Char('p'));
        let lines = render(&mut screen);
        assert_eq!(lines[0], "1 package  50.0 MiB  sorted by size");
    }

    #[test]
    fn esc_goes_back_and_r_reloads() {
        let mut screen = ready_screen(sample_inventory());
        screen.handle_key(KeyCode::Char('r'));
        assert!(screen.is_loading());
        assert_eq!(screen.handle_key(KeyCode::Esc), Next::BackToDisks);
    }

    #[test]
    fn loading_that_stops_without_a_result_is_an_error() {
        let (mut screen, sender) = loading_screen();
        drop(sender);
        screen.update();
        let lines = render(&mut screen);
        assert_eq!(lines[0], FAILED_MESSAGE);
        assert_eq!(lines[23], FAILED_HELP);
    }
}
