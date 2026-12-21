use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::text::Text;
use ratatui::widgets::{Cell, Paragraph, Wrap};

const BAR_WIDTH: usize = 8;

pub fn percent_bar(percent: u64) -> String {
    let bar = usage_bar(percent);
    format!("{bar} {percent:>3}%")
}

fn usage_bar(percent: u64) -> String {
    let exact_width = percent as f64 / 100.0 * BAR_WIDTH as f64;
    let filled = exact_width.round() as usize;
    let empty = BAR_WIDTH.saturating_sub(filled);
    "█".repeat(filled) + &"░".repeat(empty)
}

pub fn right_aligned(text: impl Into<String>) -> Cell<'static> {
    let text = Text::from(text.into());
    Cell::new(text.alignment(Alignment::Right))
}

pub fn draw_message(frame: &mut Frame, area: Rect, message: &str) {
    let paragraph = Paragraph::new(message).wrap(Wrap { trim: true });
    frame.render_widget(paragraph, area);
}

#[cfg(test)]
pub mod test_support {
    use ratatui::backend::TestBackend;
    use ratatui::{Frame, Terminal};

    pub fn render(height: u16, draw: impl FnOnce(&mut Frame)) -> Vec<String> {
        let backend = TestBackend::new(80, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(draw).unwrap();

        let buffer = terminal.backend().buffer();
        let rows = buffer.content().chunks(80);
        rows.map(row_text).collect()
    }

    fn row_text(cells: &[ratatui::buffer::Cell]) -> String {
        let text: String = cells.iter().map(|cell| cell.symbol()).collect();
        text.trim_end().to_owned()
    }
}
