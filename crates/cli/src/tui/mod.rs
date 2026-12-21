mod disks;
mod folders;
mod widgets;

use std::io;
use std::time::Duration;

use anyhow::Context;
use ratatui::crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};
use ratatui::{DefaultTerminal, Frame};

use disks::DisksScreen;
use folders::{FoldersScreen, Next};

const SCAN_REFRESH: Duration = Duration::from_millis(100);

struct App {
    disks: DisksScreen,
    folders: Option<FoldersScreen>,
}

pub fn run() -> anyhow::Result<()> {
    let mut app = App::new(DisksScreen::load());
    let mut terminal = ratatui::try_init().context("could not start the terminal interface")?;
    let result = event_loop(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, app: &mut App) -> anyhow::Result<()> {
    loop {
        app.update();
        terminal.draw(|frame| app.draw(frame))?;

        let Some(key) = next_key(app.is_scanning())? else {
            continue;
        };
        if app.is_quit(key) {
            return Ok(());
        }
        app.handle_key(key.code);
    }
}

fn next_key(is_scanning: bool) -> io::Result<Option<KeyEvent>> {
    if is_scanning && !event::poll(SCAN_REFRESH)? {
        return Ok(None);
    }
    let event = event::read()?;
    Ok(event.as_key_press_event())
}

impl App {
    fn new(disks: DisksScreen) -> Self {
        Self {
            disks,
            folders: None,
        }
    }

    fn is_scanning(&self) -> bool {
        self.folders
            .as_ref()
            .is_some_and(FoldersScreen::is_scanning)
    }

    fn update(&mut self) {
        if let Some(folders) = &mut self.folders {
            folders.update();
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        match &mut self.folders {
            Some(folders) => folders.draw(frame),
            None => self.disks.draw(frame),
        }
    }

    fn is_quit(&self, key: KeyEvent) -> bool {
        let is_ctrl_c = key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL;
        let is_esc_on_disks = key.code == KeyCode::Esc && self.folders.is_none();
        is_ctrl_c || is_esc_on_disks || key.code == KeyCode::Char('q')
    }

    fn handle_key(&mut self, key: KeyCode) {
        let Some(folders) = &mut self.folders else {
            self.handle_disks_key(key);
            return;
        };
        if folders.handle_key(key) == Next::BackToDisks {
            self.folders = None;
        }
    }

    fn handle_disks_key(&mut self, key: KeyCode) {
        match key {
            KeyCode::Enter | KeyCode::Right => self.open_folders(),
            _ => self.disks.handle_key(key),
        }
    }

    fn open_folders(&mut self) {
        let device = self.disks.selected_mounted_device();
        self.folders = device.map(FoldersScreen::open);
    }
}

#[cfg(test)]
mod tests {
    use inventux_core::disks::DisksError;

    use super::folders::tests::scanning_screen;
    use super::*;

    fn app_on_disks() -> App {
        App::new(DisksScreen::new(Err(DisksError::NotInstalled)))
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
        app.folders = Some(screen);
        assert!(app.is_scanning());
        assert!(app.is_quit(KeyCode::Char('q').into()));
        assert!(!app.is_quit(KeyCode::Esc.into()));

        app.handle_key(KeyCode::Esc);
        assert!(progress.is_cancelled());
        assert!(app.folders.is_none());
        assert!(app.is_quit(KeyCode::Esc.into()));
    }

    #[test]
    fn enter_does_nothing_without_a_mounted_device() {
        let mut app = app_on_disks();
        app.handle_key(KeyCode::Enter);
        assert!(app.folders.is_none());
    }
}
