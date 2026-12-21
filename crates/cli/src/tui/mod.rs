mod disks;

use anyhow::Context;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, KeyCode, KeyEvent, KeyModifiers};

use disks::DisksScreen;

pub fn run() -> anyhow::Result<()> {
    let mut screen = DisksScreen::load();
    let mut terminal = ratatui::try_init().context("could not start the terminal interface")?;
    let result = event_loop(&mut terminal, &mut screen);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut DefaultTerminal, screen: &mut DisksScreen) -> anyhow::Result<()> {
    loop {
        terminal.draw(|frame| screen.draw(frame))?;

        let event = event::read()?;
        let Some(key) = event.as_key_press_event() else {
            continue;
        };
        if is_quit(key) {
            return Ok(());
        }
        screen.handle_key(key.code);
    }
}

fn is_quit(key: KeyEvent) -> bool {
    let is_ctrl_c = key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL;
    is_ctrl_c || matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quits_with_q_esc_and_ctrl_c() {
        assert!(is_quit(KeyCode::Char('q').into()));
        assert!(is_quit(KeyCode::Esc.into()));
        assert!(is_quit(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL
        )));
    }

    #[test]
    fn other_keys_do_not_quit() {
        assert!(!is_quit(KeyCode::Char('c').into()));
        assert!(!is_quit(KeyCode::Char('r').into()));
    }
}
