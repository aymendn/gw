//! A plain text editor for the TUI. Works like any text box: click, type, select, undo.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Padding, Paragraph, Wrap};
use ratatui_textarea::{CursorMove, TextArea, WrapMode};

use crate::{clipboard, vault};

pub struct Editor {
    pub path: PathBuf,
    title: String,
    /// Says why a text can't be saved.
    check: fn(&str) -> Result<()>,
    area: TextArea<'static>,
    /// Shown while there's no text.
    hint: String,
    /// What the file holds, as far as we know.
    saved: String,
    /// Where the text is on screen.
    inner: Rect,
    dragging: bool,
}

impl Editor {
    /// A missing file starts empty, showing `hint`.
    pub fn open(path: &Path, title: &str, hint: &str) -> Self {
        let saved = fs::read_to_string(path).unwrap_or_default();
        let mut area = TextArea::new(saved.lines().map(str::to_owned).collect());
        area.set_wrap_mode(WrapMode::WordOrGlyph);
        area.set_cursor_line_style(Style::new());
        area.set_selection_style(Style::new().bg(Color::Blue).fg(Color::White));
        Self {
            path: path.to_owned(),
            title: title.to_owned(),
            check: |_| Ok(()),
            area,
            hint: hint.to_owned(),
            saved,
            inner: Rect::default(),
            dragging: false,
        }
    }

    pub fn check(mut self, check: fn(&str) -> Result<()>) -> Self {
        self.check = check;
        self
    }

    /// Start with some text, not saved yet.
    pub fn insert(&mut self, text: &str) {
        self.area.insert_str(text);
    }

    pub fn text(&self) -> String {
        let text = self.area.lines().join("\n");
        match text.is_empty() || text.ends_with('\n') {
            true => text,
            false => text + "\n",
        }
    }

    pub fn changed(&self) -> bool {
        // A missing last newline, or Windows line ends, aren't edits.
        !self.text().lines().eq(self.saved.lines())
    }

    /// Show what's in the file now, unless there are edits.
    pub fn reload(&mut self) {
        let now = fs::read_to_string(&self.path).unwrap_or_default();
        if now != self.saved && !self.changed() {
            *self = Self::open(&self.path, &self.title, &self.hint).check(self.check);
        }
    }

    pub fn save(&mut self) -> Result<()> {
        if !self.changed() {
            return Ok(());
        }
        let now = fs::read_to_string(&self.path).unwrap_or_default();
        if now != self.saved {
            // Saving once more is then a choice.
            self.saved = now;
            anyhow::bail!("something else changed this file meanwhile");
        }
        let text = self.text();
        (self.check)(&text)?;
        let folder = self.path.parent().context("no folder")?;
        fs::create_dir_all(folder)?;
        vault::atomic_write(&self.path, text.as_bytes())?;
        self.saved = text;
        Ok(())
    }

    pub fn contains(&self, x: u16, y: u16) -> bool {
        self.inner.contains(Position { x, y })
    }

    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.area.insert_str(text);
    }

    pub fn key(&mut self, key: KeyEvent) {
        use KeyCode::*;
        let has = |m| key.modifiers.intersects(m);
        // Command, on terminals that pass it on.
        let ctrl = has(KeyModifiers::CONTROL | KeyModifiers::SUPER);
        let alt = has(KeyModifiers::ALT);
        let word = ctrl || alt;
        let page = self.inner.height.max(2) - 1;
        match key.code {
            Char(c) if ctrl => match c.to_ascii_lowercase() {
                'a' => self.area.select_all(),
                'c' => self.copy(),
                'x' => {
                    if self.selecting() {
                        self.area.cut();
                        clipboard::copy(&self.area.yank_text());
                    }
                }
                'v' => {
                    let text = clipboard::paste().unwrap_or_else(|| self.area.yank_text());
                    self.paste(&text);
                }
                'z' if has(KeyModifiers::SHIFT) => drop(self.area.redo()),
                'z' => drop(self.area.undo()),
                'y' => drop(self.area.redo()),
                'e' => self.go(CursorMove::End, false),
                'w' => drop(self.area.delete_word()),
                'u' => drop(self.area.delete_line_by_head()),
                'k' => drop(self.area.delete_line_by_end()),
                _ => {}
            },
            // What macOS terminals send for Option+Left and Option+Right.
            Char('b') if alt => self.go(CursorMove::WordBack, false),
            Char('f') if alt => self.go(CursorMove::WordForward, false),
            Char(c) => self.area.insert_char(c),
            Enter => self.area.insert_newline(),
            Tab => drop(self.area.insert_str("  ")),
            Backspace if word => drop(self.area.delete_word()),
            Backspace => drop(self.area.delete_char()),
            Delete if word => drop(self.area.delete_next_word()),
            Delete => drop(self.area.delete_next_char()),
            code => {
                let shift = has(KeyModifiers::SHIFT);
                let (step, times) = match code {
                    Left if word => (CursorMove::WordBack, 1),
                    Right if word => (CursorMove::WordForward, 1),
                    Left => (CursorMove::Back, 1),
                    Right => (CursorMove::Forward, 1),
                    Up if word => (CursorMove::Top, 1),
                    Down if word => (CursorMove::Bottom, 1),
                    Up => (CursorMove::Up, 1),
                    Down => (CursorMove::Down, 1),
                    Home if ctrl => (CursorMove::Top, 1),
                    End if ctrl => (CursorMove::Bottom, 1),
                    Home => (CursorMove::Head, 1),
                    End => (CursorMove::End, 1),
                    PageUp => (CursorMove::Up, page),
                    PageDown => (CursorMove::Down, page),
                    _ => return,
                };
                for _ in 0..times {
                    self.go(step, shift);
                }
            }
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) {
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let at = self.position(event);
                self.go(at, event.modifiers.contains(KeyModifiers::SHIFT));
                self.dragging = true;
            }
            MouseEventKind::Drag(MouseButton::Left) if self.dragging => {
                let step = if event.row < self.inner.y {
                    CursorMove::Up
                } else if event.row >= self.inner.bottom() {
                    CursorMove::Down
                } else {
                    self.position(event)
                };
                self.go(step, true);
            }
            MouseEventKind::Up(_) => {
                self.dragging = false;
                if !self.selecting() {
                    self.area.cancel_selection();
                }
            }
            MouseEventKind::ScrollUp => self.area.scroll((-3, 0)),
            MouseEventKind::ScrollDown => self.area.scroll((3, 0)),
            _ => {}
        }
    }

    /// Is at least one letter selected?
    fn selecting(&self) -> bool {
        self.area.selection_range().is_some_and(|(a, b)| a != b)
    }

    fn copy(&mut self) {
        if !self.selecting() {
            return;
        }
        // Copying unselects; put the selection back.
        let range = self.area.selection_range();
        self.area.copy();
        clipboard::copy(&self.area.yank_text());
        if let Some((from, to)) = range {
            self.go(jump(from.0, from.1), false);
            self.go(jump(to.0, to.1), true);
        }
    }

    fn go(&mut self, step: CursorMove, select: bool) {
        match select {
            true if !self.area.is_selecting() => self.area.start_selection(),
            false => self.area.cancel_selection(),
            _ => {}
        }
        self.area.move_cursor(step);
    }

    fn position(&self, event: MouseEvent) -> CursorMove {
        let (top, left) = self.area.scroll_offset();
        let row = top + event.row.saturating_sub(self.inner.y);
        let col = left + event.column.saturating_sub(self.inner.x);
        let at = self.area.screen_to_data(row.into(), col.into());
        jump(at.0, at.1)
    }

    pub fn draw(&mut self, frame: &mut Frame, rect: Rect, editing: bool) {
        let mark = if self.changed() { " •" } else { "" };
        let mut block = Block::bordered()
            .title(format!(" {}{mark} ", self.title))
            .padding(Padding::horizontal(1));
        let mut cursor = Style::new();
        if editing {
            block = block.border_style(Style::new().fg(Color::Cyan));
            cursor = cursor.add_modifier(Modifier::REVERSED);
        }
        self.inner = block.inner(rect);
        self.area.set_cursor_style(cursor);
        frame.render_widget(block, rect);
        if editing || !self.area.is_empty() {
            frame.render_widget(&self.area, self.inner);
        } else {
            let hint = Paragraph::new(self.hint.as_str()).style(Style::new().fg(Color::DarkGray));
            frame.render_widget(hint.wrap(Wrap { trim: false }), self.inner);
        }
    }
}

fn jump(row: usize, col: usize) -> CursorMove {
    let small = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    CursorMove::Jump(small(row), small(col))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn editor(text: &str) -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folder/x.md");
        if !text.is_empty() {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
        }
        let mut e = Editor::open(&path, "x", "Write here");
        screen(&mut e);
        (dir, e)
    }
    fn screen(e: &mut Editor) -> String {
        let mut t = Terminal::new(TestBackend::new(24, 8)).unwrap();
        let editing = !e.area.is_empty();
        t.draw(|f| e.draw(f, f.area(), editing)).unwrap();
        t.backend().to_string()
    }
    fn press(e: &mut Editor, code: KeyCode, m: KeyModifiers) {
        e.key(KeyEvent::new(code, m));
    }
    fn mouse(e: &mut Editor, kind: MouseEventKind, column: u16, row: u16) {
        let modifiers = KeyModifiers::NONE;
        e.mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers,
        });
        screen(e);
    }

    #[test]
    fn types_selects_and_saves_like_a_text_box() {
        let (none, ctrl, shift) = (
            KeyModifiers::NONE,
            KeyModifiers::CONTROL,
            KeyModifiers::SHIFT,
        );
        let (_dir, mut e) = editor("");
        assert!(screen(&mut e).contains("Write here") && !e.changed());
        e.save().unwrap();
        assert!(!e.path.exists(), "nothing written, so no file");
        for c in "hello you".chars() {
            press(&mut e, KeyCode::Char(c), none);
        }
        assert!(screen(&mut e).contains("x •"));
        // Select the last word and type over it.
        for _ in 0..3 {
            press(&mut e, KeyCode::Left, shift);
        }
        press(&mut e, KeyCode::Char('m'), none);
        press(&mut e, KeyCode::Char('e'), none);
        assert_eq!(e.text(), "hello me\n");
        e.save().unwrap();
        assert_eq!(fs::read_to_string(&e.path).unwrap(), "hello me\n");
        assert!(!e.changed());
        press(&mut e, KeyCode::Char('a'), ctrl);
        press(&mut e, KeyCode::Backspace, none);
        assert_eq!(e.text(), "");
        press(&mut e, KeyCode::Char('z'), ctrl);
        assert_eq!(e.text(), "hello me\n");
        e.paste("\r\nmore");
        assert_eq!(e.text(), "hello me\nmore\n");
    }

    #[test]
    fn the_mouse_places_the_cursor_and_selects_in_wrapped_text() {
        let left = MouseButton::Left;
        // 20 columns of text: wraps after "four ".
        let (_dir, mut e) = editor("one two three four five six\nlast\n");
        assert!(e.contains(2, 1) && !e.contains(0, 0));
        mouse(&mut e, MouseEventKind::Down(left), 2, 2); // the f of "five"
        mouse(&mut e, MouseEventKind::Drag(left), 6, 2);
        mouse(&mut e, MouseEventKind::Up(left), 6, 2);
        press(&mut e, KeyCode::Char('5'), KeyModifiers::NONE);
        assert_eq!(e.text(), "one two three four 5 six\nlast\n");
        // A click alone selects nothing; below the text is its end.
        mouse(&mut e, MouseEventKind::Down(left), 20, 6);
        mouse(&mut e, MouseEventKind::Up(left), 20, 6);
        press(&mut e, KeyCode::Char('!'), KeyModifiers::NONE);
        assert_eq!(e.text(), "one two three four 5 six\nlast!\n");
    }

    #[test]
    fn never_silently_overwrites() {
        let (_dir, mut e) = editor("a\n");
        fs::write(&e.path, "b\n").unwrap();
        e.reload();
        assert_eq!(e.text(), "b\n");
        press(&mut e, KeyCode::Char('x'), KeyModifiers::NONE);
        fs::write(&e.path, "c\n").unwrap();
        e.reload();
        assert_eq!(e.text(), "xb\n", "edits stay");
        assert!(e.save().is_err());
        assert_eq!(fs::read_to_string(&e.path).unwrap(), "c\n");
        e.save().unwrap();
        assert_eq!(fs::read_to_string(&e.path).unwrap(), "xb\n");

        let mut e = Editor::open(&e.path, "x", "").check(|_| anyhow::bail!("no good"));
        press(&mut e, KeyCode::Char('y'), KeyModifiers::NONE);
        assert!(e.save().is_err() && e.changed());
    }
}
