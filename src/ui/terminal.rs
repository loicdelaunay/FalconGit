//! Integrated terminal: a PTY (ConPTY on Windows) rendered with a VT100 parser.

use super::Ctx;
use crate::tab::RepoTab;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Ui, Vec2};
use parking_lot::Mutex;
use portable_pty::{CommandBuilder, PtySize};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct Terminal {
    parser: Arc<Mutex<vt100::Parser>>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    alive: Arc<AtomicBool>,
    size: (u16, u16),
    scroll: usize,
}

impl Terminal {
    pub fn spawn(cwd: &str, shell: &str, ctx: egui::Context) -> anyhow::Result<Self> {
        let pty = portable_pty::native_pty_system();
        let size = PtySize { rows: 24, cols: 100, pixel_width: 0, pixel_height: 0 };
        let pair = pty.openpty(size)?;
        let mut cmd = if shell.trim().is_empty() {
            #[cfg(windows)]
            {
                CommandBuilder::new("powershell.exe")
            }
            #[cfg(not(windows))]
            {
                CommandBuilder::new_default_prog()
            }
        } else {
            let parts = crate::git::cli::split_args(shell);
            let mut c = CommandBuilder::new(&parts[0]);
            c.args(&parts[1..]);
            c
        };
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let parser = Arc::new(Mutex::new(vt100::Parser::new(size.rows, size.cols, 2000)));
        let alive = Arc::new(AtomicBool::new(true));
        {
            let parser = parser.clone();
            let alive = alive.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            parser.lock().process(&buf[..n]);
                            ctx.request_repaint();
                        }
                    }
                }
                alive.store(false, Ordering::Relaxed);
                ctx.request_repaint();
            });
        }
        Ok(Self { parser, writer, master: pair.master, child, alive, size: (size.rows, size.cols), scroll: 0 })
    }

    fn send(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
        self.scroll = 0;
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        if (rows, cols) != self.size && rows > 1 && cols > 1 {
            self.size = (rows, cols);
            let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
            self.parser.lock().screen_mut().set_size(rows, cols);
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn ansi(i: u8, dark: bool) -> Color32 {
    const BASE: [(u8, u8, u8); 16] = [
        (0x1e, 0x1e, 0x1e),
        (0xcd, 0x31, 0x31),
        (0x0d, 0xbc, 0x79),
        (0xe5, 0xe5, 0x10),
        (0x24, 0x72, 0xc8),
        (0xbc, 0x3f, 0xbc),
        (0x11, 0xa8, 0xcd),
        (0xe5, 0xe5, 0xe5),
        (0x66, 0x66, 0x66),
        (0xf1, 0x4c, 0x4c),
        (0x23, 0xd1, 0x8b),
        (0xf5, 0xf5, 0x43),
        (0x3b, 0x8e, 0xea),
        (0xd6, 0x70, 0xd6),
        (0x29, 0xb8, 0xdb),
        (0xff, 0xff, 0xff),
    ];
    match i {
        0..=15 => {
            let (r, g, b) = BASE[i as usize];
            if !dark && i == 7 {
                return Color32::from_rgb(0x33, 0x33, 0x33);
            }
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = i - 16;
            let c = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(c(i / 36), c((i / 6) % 6), c(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

fn color(c: vt100::Color, default: Color32, dark: bool) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) => ansi(i, dark),
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

fn key_bytes(key: egui::Key, m: egui::Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    use egui::Key::*;
    let arrow = |c: u8| if app_cursor { vec![0x1b, b'O', c] } else { vec![0x1b, b'[', c] };
    Some(match key {
        Enter => b"\r".to_vec(),
        Backspace => vec![0x7f],
        Tab => if m.shift { b"\x1b[Z".to_vec() } else { b"\t".to_vec() },
        Escape => vec![0x1b],
        ArrowUp => arrow(b'A'),
        ArrowDown => arrow(b'B'),
        ArrowRight => arrow(b'C'),
        ArrowLeft => arrow(b'D'),
        Home => b"\x1b[H".to_vec(),
        End => b"\x1b[F".to_vec(),
        PageUp => b"\x1b[5~".to_vec(),
        PageDown => b"\x1b[6~".to_vec(),
        Delete => b"\x1b[3~".to_vec(),
        Insert => b"\x1b[2~".to_vec(),
        _ => {
            if m.ctrl && !m.alt {
                let name = key.name();
                if name.len() == 1 {
                    let c = name.as_bytes()[0].to_ascii_lowercase();
                    if c.is_ascii_lowercase() {
                        return Some(vec![c - b'a' + 1]);
                    }
                }
            }
            return None;
        }
    })
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    if tab.terminal.as_ref().map(|t| !t.alive.load(Ordering::Relaxed)).unwrap_or(false) {
        ui.horizontal(|ui| {
            ui.label("The shell has exited.");
            if ui.button("Restart").clicked() {
                tab.terminal = None;
            }
        });
        return;
    }
    if tab.terminal.is_none() {
        match Terminal::spawn(&tab.workdir(), &cx.settings.terminal_shell, ui.ctx().clone()) {
            Ok(t) => tab.terminal = Some(t),
            Err(e) => {
                ui.label(egui::RichText::new(format!("Cannot start terminal: {e}")).color(pal.error));
                return;
            }
        }
    }
    let term = tab.terminal.as_mut().unwrap();
    let font = FontId::monospace(13.0);
    let (cw, ch) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let avail = ui.available_size();
    let cols = ((avail.x - 8.0) / cw).floor().max(10.0) as u16;
    let rows = ((avail.y - 4.0) / ch).floor().max(3.0) as u16;
    term.resize(rows, cols);
    let (rect, resp) = ui.allocate_exact_size(avail, Sense::click());
    let id = resp.id;
    if resp.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
        });
    }
    let bg = if pal.dark { Color32::from_rgb(0x12, 0x14, 0x18) } else { Color32::from_rgb(0xfb, 0xfb, 0xfb) };
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    if focused {
        ui.painter().rect_stroke(rect, CornerRadius::same(4), egui::Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
    }
    // input
    if focused {
        let app_cursor = term.parser.lock().screen().application_cursor();
        let bracketed = term.parser.lock().screen().bracketed_paste();
        let events = ui.input(|i| i.events.clone());
        for e in events {
            match e {
                egui::Event::Text(t) => term.send(t.as_bytes()),
                egui::Event::Paste(t) => {
                    if bracketed {
                        term.send(b"\x1b[200~");
                        term.send(t.as_bytes());
                        term.send(b"\x1b[201~");
                    } else {
                        term.send(t.as_bytes());
                    }
                }
                egui::Event::Copy => {
                    let text = term.parser.lock().screen().contents();
                    ui.ctx().copy_text(text);
                }
                egui::Event::Key { key, pressed: true, modifiers, .. } => {
                    if let Some(b) = key_bytes(key, modifiers, app_cursor) {
                        term.send(&b);
                    }
                }
                _ => {}
            }
        }
    }
    // scrollback with the mouse wheel
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy != 0.0 {
            let lines = (dy / ch).round() as i64;
            term.scroll = (term.scroll as i64 + lines).clamp(0, 2000) as usize;
        }
    }
    let mut parser = term.parser.lock();
    parser.screen_mut().set_scrollback(term.scroll);
    let screen = parser.screen();
    let fg_default = pal.text;
    let (srows, scols) = screen.size();
    for r in 0..srows {
        let mut job = LayoutJob::default();
        let mut c = 0;
        while c < scols {
            let Some(cell) = screen.cell(r, c) else { break };
            if cell.is_wide_continuation() {
                c += 1;
                continue;
            }
            let mut fg = color(cell.fgcolor(), fg_default, pal.dark);
            let mut bgc = color(cell.bgcolor(), Color32::TRANSPARENT, pal.dark);
            if cell.inverse() {
                std::mem::swap(&mut fg, &mut bgc);
                if fg == Color32::TRANSPARENT {
                    fg = bg;
                }
                if bgc == Color32::TRANSPARENT {
                    bgc = fg_default;
                }
            }
            if cell.dim() {
                fg = fg.gamma_multiply(0.6);
            }
            let text = if cell.has_contents() { cell.contents().to_string() } else { " ".to_string() };
            let mut fmt = TextFormat::simple(font.clone(), fg);
            fmt.background = bgc;
            fmt.italics = cell.italic();
            if cell.underline() {
                fmt.underline = egui::Stroke::new(1.0, fg);
            }
            job.append(&text, 0.0, fmt);
            c += 1;
        }
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().with_clip_rect(rect).galley(Pos2::new(rect.left() + 4.0, rect.top() + 2.0 + r as f32 * ch), galley, fg_default);
    }
    if focused && term.scroll == 0 && !screen.hide_cursor() {
        let (cr, cc) = screen.cursor_position();
        let cur = Rect::from_min_size(Pos2::new(rect.left() + 4.0 + cc as f32 * cw, rect.top() + 2.0 + cr as f32 * ch), Vec2::new(cw, ch));
        ui.painter().rect_filled(cur, CornerRadius::ZERO, pal.accent.gamma_multiply(0.7));
    }
}
