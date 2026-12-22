use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::config::ProxyConfig;
use crate::doctor::JobFacts;
use crate::host::{Host, HostRef};

struct TestHost;

pub(crate) const HOST: HostRef = &TestHost;

impl Host for TestHost {
    fn embeds_web_ui(&self) -> bool {
        false
    }

    fn scheduled_jobs(&self) -> JobFacts {
        JobFacts {
            runnable: 0,
            missing: Vec::new(),
            needs_checkout: Vec::new(),
        }
    }

    fn lesson_relations_enabled(&self, _: &ProxyConfig) -> bool {
        false
    }
}

pub(crate) fn render_to_lines<F: FnOnce(&mut ratatui::Frame, ratatui::layout::Rect)>(
    w: u16,
    h: u16,
    draw_fn: F,
) -> Vec<String> {
    let backend = TestBackend::new(w, h);
    let mut terminal = match Terminal::new(backend) {
        Ok(t) => t,
        Err(e) => panic!("TestBackend terminal must construct: {e}"),
    };
    if let Err(e) = terminal.draw(|frame| draw_fn(frame, frame.area())) {
        panic!("draw must not error: {e}");
    }
    let buffer = terminal.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .collect()
}

pub(crate) fn render_to_string<F: FnOnce(&mut ratatui::Frame, ratatui::layout::Rect)>(
    w: u16,
    h: u16,
    draw_fn: F,
) -> String {
    render_to_lines(w, h, draw_fn).join("\n")
}
