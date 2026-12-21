mod apps;
mod disks;
mod folders;
mod widgets;

use std::io;
use std::time::Duration;

use anyhow::Context;
use inventux_core::apps::Inventory;
use ratatui::crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};
use ratatui::{DefaultTerminal, Frame};

use apps::AppsScreen;
use disks::DisksScreen;
use folders::FoldersScreen;

const BUSY_REFRESH: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Stay,
    BackToDisks,
}

struct App {
    disks: DisksScreen,
    screen: Screen,
    list_apps: fn() -> Inventory,
}

enum Screen {
    Disks,
    Folders(FoldersScreen),
    Apps(AppsScreen),
}

pub fn run() -> anyhow::Result<()> {
    let mut app = App::new(DisksScreen::load(), inventux_core::apps::list);
    let mut terminal = ratatui::try_init().context("could not start the terminal interface")?;
    let result = event_loop(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> anyhow::Result<()> {
    loop {
        app.update();
        terminal.draw(|frame| app.draw(frame))?;

        let Some(key) = next_key(app.is_busy())? else {
            continue;
        };
        if app.is_quit(key) {
            return Ok(());
        }
        app.handle_key(key.code);
    }
}

fn next_key(is_busy: bool) -> io::Result<Option<KeyEvent>> {
    if is_busy && !event::poll(BUSY_REFRESH)? {
        return Ok(None);
    }
    let event = event::read()?;
    Ok(event.as_key_press_event())
}

impl App {
    fn new(disks: DisksScreen, list_apps: fn() -> Inventory) -> Self {
        Self {
            disks,
            screen: Screen::Disks,
            list_apps,
        }
    }

    fn is_busy(&self) -> bool {
        match &self.screen {
            Screen::Disks => false,
            Screen::Folders(folders) => folders.is_scanning(),
            Screen::Apps(apps) => apps.is_loading(),
        }
    }

    fn update(&mut self) {
        match &mut self.screen {
            Screen::Disks => {}
            Screen::Folders(folders) => folders.update(),
            Screen::Apps(apps) => apps.update(),
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        match &mut self.screen {
            Screen::Disks => self.disks.draw(frame),
            Screen::Folders(folders) => folders.draw(frame),
            Screen::Apps(apps) => apps.draw(frame),
        }
    }

    fn is_quit(&self, key: KeyEvent) -> bool {
        let is_ctrl_c = key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL;
        let is_on_disks = matches!(self.screen, Screen::Disks);
        let is_esc_on_disks = key.code == KeyCode::Esc && is_on_disks;
        is_ctrl_c || is_esc_on_disks || key.code == KeyCode::Char('q')
    }

    fn handle_key(&mut self, key: KeyCode) {
        let next = match &mut self.screen {
            Screen::Disks => {
                self.handle_disks_key(key);
                return;
            }
            Screen::Folders(folders) => folders.handle_key(key),
            Screen::Apps(apps) => apps.handle_key(key),
        };
        if next == Next::BackToDisks {
            self.screen = Screen::Disks;
        }
    }

    fn handle_disks_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Enter | KeyCode::Right => self.open_folders(),
            KeyCode::Char('a') => self.screen = Screen::Apps(AppsScreen::open(self.list_apps)),
            _ => self.disks.handle_key(key),
        }
    }

    fn open_folders(&mut self) {
        let Some(device) = self.disks.selected_mounted_device() else {
            return;
        };
        self.screen = Screen::Folders(FoldersScreen::open(device));
    }
}

#[cfg(test)]
mod tests {
    use inventux_core::disks::DisksError;

    use super::folders::tests::scanning_screen;
    use super::*;

    fn no_apps() -> Inventory {
        Inventory::default()
    }

    fn app_on_disks() -> App {
        App::new(DisksScreen::new(Err(DisksError::NotInstalled)), no_apps)
    }

    #[test]
    fn quits_with_q_esc_and_ctrl_c() {
        let app = app_on_disks();
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(app.is_quit(KeyCode::Char('q').into()));
        assert!(app.is_quit(KeyCode::Esc.into()));
        assert!(app.is_quit(ctrl_c));
    }

    #[test]
    fn other_keys_do_not_quit() {
        let app = app_on_disks();
        assert!(!app.is_quit(KeyCode::Char('c').into()));
        assert!(!app.is_quit(KeyCode::Char('r').into()));
    }

    #[test]
    fn esc_leaves_the_folders_before_quitting() {
        let (screen, _sender, progress) = scanning_screen();
        let mut app = app_on_disks();
        app.screen = Screen::Folders(screen);
        assert!(app.is_busy());
        assert!(app.is_quit(KeyCode::Char('q').into()));
        assert!(!app.is_quit(KeyCode::Esc.into()));

        app.handle_key(KeyCode::Esc);
        assert!(progress.is_cancelled());
        assert!(matches!(app.screen, Screen::Disks));
        assert!(app.is_quit(KeyCode::Esc.into()));
    }

    #[test]
    fn enter_does_nothing_without_a_mounted_device() {
        let mut app = app_on_disks();
        app.handle_key(KeyCode::Enter);
        assert!(matches!(app.screen, Screen::Disks));
    }

    #[test]
    fn a_opens_the_apps_and_esc_comes_back() {
        let mut app = app_on_disks();
        app.handle_key(KeyCode::Char('a'));
        assert!(matches!(app.screen, Screen::Apps(_)));
        assert!(app.is_quit(KeyCode::Char('q').into()));
        assert!(!app.is_quit(KeyCode::Esc.into()));

        app.handle_key(KeyCode::Esc);
        assert!(matches!(app.screen, Screen::Disks));
    }

    #[test]
    fn loading_apps_keeps_the_screen_refreshing() {
        let (screen, _sender) = apps::tests::loading_screen();
        let mut app = app_on_disks();
        app.screen = Screen::Apps(screen);
        assert!(app.is_busy());
    }
}
