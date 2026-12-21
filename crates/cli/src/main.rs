mod format;
mod tui;

fn main() -> anyhow::Result<()> {
    tui::run()
}
