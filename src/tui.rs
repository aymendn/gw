//! `gw tui`: your apps, adding more, secrets, skills and the call log.
//!
//! Anything that needs a prompt or a browser leaves the TUI, runs the same `gw` command you
//! would type, and comes back. Skills and the config are edited right here.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result};
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListState, Padding, Paragraph, Tabs, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::config::{Config, valid_id};
use crate::editor::Editor;
use crate::home::GwHome;
use crate::index::Index;
use crate::manage::{self, ServerRow};
use crate::skills::{self, Skill};
use crate::vault::Vault;
use crate::{audit, catalog, packs};

const TABS: [&str; 5] = ["Apps", "Add", "Secrets", "Skills", "Log"];
const SERVERS: usize = 0;
const ADD: usize = 1;
const SECRETS: usize = 2;
const SKILLS: usize = 3;

struct App {
    home: GwHome,
    tab: usize,
    list: ListState,
    service: String,
    servers: Vec<ServerRow>,
    /// Names only. `Err` explains why they can't be listed.
    secrets: Result<Vec<String>, String>,
    skills: Vec<SkillRow>,
    audit: Vec<audit::Entry>,
    /// The right half of the screen, and whether keys go there.
    editor: Option<Editor>,
    editing: bool,
    /// Saving failed; leaving again throws the edits away.
    unsaved: bool,
    /// Where the list is on screen.
    list_area: Rect,
    /// What's typed in the Add tab, and the apps it finds.
    query: String,
    found: Vec<(String, catalog::App)>,
    message: String,
    /// Asking for the name of a new secret or skill.
    naming: Option<String>,
    /// Secret or skill waiting for a yes/no.
    deleting: Option<String>,
}

/// What a key press asks the main loop to do.
enum Action {
    None,
    Quit,
    /// Leave the TUI, run `gw <args>`, come back.
    Gw(Vec<String>),
}

/// A line in the Skills tab.
#[derive(Debug, PartialEq)]
enum SkillRow {
    /// An app, which is also its notes.
    Notes {
        app: String,
        skill: Option<Skill>,
    },
    Skill(Skill),
    /// Comes with the app: (name, description).
    Offered(String, String),
    /// Could be downloaded.
    Missing(String),
}

fn skill_rows(home: &GwHome) -> Vec<SkillRow> {
    let config = Config::load(home).unwrap_or_default();
    let (apps, general) = skills::overview(home, &config, &Index::load(home));
    let mut rows = Vec::new();
    for app in apps {
        let mut notes = app.notes;
        let at = notes.iter().position(|s| s.name == app.name);
        rows.push(SkillRow::Notes {
            skill: at.map(|i| notes.remove(i)),
            app: app.name,
        });
        rows.extend(notes.into_iter().map(SkillRow::Skill));
        rows.extend(app.skills.into_iter().map(SkillRow::Skill));
        let offered = app.offered.into_iter();
        rows.extend(offered.map(|(name, about)| SkillRow::Offered(name, about)));
        rows.extend(app.missing.into_iter().map(SkillRow::Missing));
    }
    // Left over: general skills, and those of apps that aren't connected.
    let of_apps: Vec<String> = general
        .iter()
        .filter_map(|s| s.app().map(str::to_owned))
        .collect();
    let (apps, general): (Vec<_>, Vec<_>) = general
        .into_iter()
        .partition(|s| s.app().is_some() || of_apps.contains(&s.name));
    for skill in apps {
        let app = skill.app().unwrap_or(&skill.name).to_owned();
        let known = |r: &SkillRow| matches!(r, SkillRow::Notes { app: a, .. } if *a == app);
        if skill.app().is_none() {
            let skill = Some(skill);
            rows.push(SkillRow::Notes { app, skill });
        } else {
            if !rows.iter().any(known) {
                rows.push(SkillRow::Notes { app, skill: None });
            }
            rows.push(SkillRow::Skill(skill));
        }
    }
    rows.extend(general.into_iter().map(SkillRow::Skill));
    rows
}

impl SkillRow {
    /// The skill's file, if it's one to edit.
    fn file(&self, home: &GwHome) -> Option<(PathBuf, String)> {
        match self {
            Self::Skill(s) | Self::Notes { skill: Some(s), .. } => {
                Some((s.path.clone(), s.name.clone()))
            }
            Self::Notes { app, skill: None } => {
                Some((home.skills().join(format!("{app}.md")), app.clone()))
            }
            _ => None,
        }
    }

    fn line(&self) -> Line<'static> {
        let dim = Style::new().fg(Color::DarkGray);
        // Under its app, an app's skill needs no prefix.
        let short = |name: &str| format!("  {}", name.split_once('/').map_or(name, |(_, n)| n));
        match self {
            Self::Notes { app, skill } => {
                let hint = if skill.is_some() {
                    ""
                } else {
                    "  no notes yet"
                };
                let bold = Style::new().add_modifier(Modifier::BOLD);
                Line::from(vec![
                    Span::styled(app.clone(), bold),
                    Span::styled(hint, dim),
                ])
            }
            Self::Skill(s) if s.app().is_some() => Line::from(short(&s.name)),
            Self::Skill(s) => Line::from(s.name.clone()),
            Self::Offered(name, _) => Line::from(vec![
                Span::raw(short(name)),
                Span::styled("  from the app", dim),
            ]),
            Self::Missing(name) => Line::styled(format!("{}  + add", short(name)), dim),
        }
    }

    fn about(&self) -> String {
        match self {
            Self::Offered(_, about) => {
                format!("{about}\n\nThis comes with the app and is always up to date.")
            }
            Self::Missing(name) => {
                let app = name.split('/').next().unwrap_or_default();
                format!(
                    "Published by the makers of {app}.\n\nPress enter to add it. For all of them: gw skills add {app}"
                )
            }
            _ => String::new(),
        }
    }
}

pub fn run(home: &GwHome) -> Result<()> {
    // Before the screen is taken over, in case an old vault needs moving (it may ask).
    if Vault::exists(home) {
        Vault::open(home)?;
    }
    let mut app = App::new(home.clone());
    let mut terminal = start();
    let on_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        end();
        on_panic(info);
    }));
    let result = app.main_loop(&mut terminal);
    end();
    result
}

fn start() -> DefaultTerminal {
    let terminal = ratatui::init();
    let _ = execute!(
        std::io::stdout(),
        event::EnableMouseCapture,
        event::EnableBracketedPaste
    );
    terminal
}

fn end() {
    let _ = execute!(
        std::io::stdout(),
        event::DisableBracketedPaste,
        event::DisableMouseCapture
    );
    ratatui::restore();
}

impl App {
    fn new(home: GwHome) -> Self {
        let mut app = Self {
            home,
            tab: SERVERS,
            list: ListState::default().with_selected(Some(0)),
            service: String::new(),
            servers: Vec::new(),
            secrets: Ok(Vec::new()),
            skills: Vec::new(),
            audit: Vec::new(),
            editor: None,
            editing: false,
            unsaved: false,
            list_area: Rect::default(),
            query: String::new(),
            found: catalog::search(""),
            message: String::new(),
            naming: None,
            deleting: None,
        };
        app.refresh();
        app
    }

    fn refresh(&mut self) {
        match manage::overview(&self.home) {
            Ok(o) => {
                self.service = o.service;
                self.servers = o.servers;
            }
            Err(e) => self.message = format!("{e:#}"),
        }
        if self.tab == SECRETS {
            self.secrets = self.secret_names().map_err(|e| format!("{e:#}"));
        }
        self.skills = skill_rows(&self.home);
        self.audit = audit::recent(&self.home, 200);
        let last = self.len().saturating_sub(1);
        self.list
            .select(Some(self.list.selected().unwrap_or(0).min(last)));
        self.show_selected();
    }

    /// Put the selected skill in the right half of the screen.
    fn show_selected(&mut self) {
        if self.editing || self.tab != SKILLS {
            return;
        }
        let Some((path, name)) = self
            .selected(&self.skills)
            .and_then(|row| row.file(&self.home))
        else {
            self.editor = None;
            return;
        };
        match &mut self.editor {
            Some(editor) if editor.path == path => editor.reload(),
            _ => {
                let hint = format!(
                    "How do you like {name} used? Write it here in plain words. Agents read it before using {name}."
                );
                self.editor = Some(Editor::open(&path, &name, &hint));
            }
        }
    }

    /// Save and go back to the list. False if it couldn't be saved.
    fn stop_editing(&mut self) -> bool {
        let Some(editor) = &mut self.editor else {
            self.editing = false;
            return true;
        };
        let was_changed = editor.changed();
        if !self.unsaved
            && let Err(e) = editor.save()
        {
            self.message =
                format!("Not saved: {e:#}. Esc again discards your changes, ctrl+s saves them.");
            self.unsaved = true;
            return false;
        }
        let path = editor.path.clone();
        if was_changed && !self.unsaved {
            self.message = "Saved.".into();
        }
        (self.editing, self.unsaved) = (false, false);
        self.editor = None;
        self.refresh();
        if self.tab == SKILLS {
            // A new skill now has a line of its own.
            let is_it = |row: &SkillRow| row.file(&self.home).is_some_and(|(p, _)| p == path);
            if let Some(i) = self.skills.iter().position(is_it) {
                self.list.select(Some(i));
            }
            self.show_selected();
        }
        true
    }

    fn secret_names(&self) -> Result<Vec<String>> {
        if !Vault::exists(&self.home) {
            anyhow::bail!("gw isn't set up yet. Press v to set it up.");
        }
        let vault = Vault::open(&self.home)?;
        Ok(vault.data.secrets.keys().cloned().collect())
    }

    fn len(&self) -> usize {
        match self.tab {
            SERVERS => self.servers.len(),
            ADD => self.found.len(),
            SECRETS => self.secrets.as_ref().map_or(0, Vec::len),
            SKILLS => self.skills.len(),
            _ => self.audit.len(),
        }
    }

    fn main_loop(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        loop {
            terminal.draw(|f| self.draw(f))?;
            if !event::poll(Duration::from_secs(2))? {
                // Only the live status; the vault is not reopened on a timer.
                if self.tab != SECRETS {
                    self.refresh();
                }
                continue;
            }
            let action = match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
                Event::Mouse(mouse) => self.mouse(mouse),
                Event::Paste(text) => {
                    self.paste(&text);
                    Action::None
                }
                _ => Action::None,
            };
            match action {
                Action::None => {}
                Action::Quit => return Ok(()),
                Action::Gw(args) => {
                    let mut cmd = Command::new(std::env::current_exe()?);
                    cmd.args(args).env("GW_HOME", self.home.root());
                    self.leave_and_run(terminal, cmd);
                }
            }
        }
    }

    fn leave_and_run(&mut self, terminal: &mut DefaultTerminal, mut cmd: Command) {
        end();
        let result = cmd.status().context("could not run it");
        println!("\nPress Enter to go back.");
        let _ = std::io::stdin().read_line(&mut String::new());
        *terminal = start();
        self.message = match result {
            Ok(status) if status.success() => String::new(),
            Ok(status) => format!("Command failed ({status})"),
            Err(e) => format!("{e:#}"),
        };
        self.refresh();
    }

    fn selected<'a, T>(&self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.list.selected()?)
    }

    fn key(&mut self, key: KeyEvent) -> Action {
        if self.editing {
            self.editing_key(key);
            return Action::None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Char('c') => Action::Quit,
                _ => Action::None,
            };
        }
        if let Some(name) = self.deleting.take() {
            if key.code != KeyCode::Char('y') {
                return Action::None;
            }
            if self.tab == SECRETS {
                return Action::Gw(vec!["secret".into(), "rm".into(), name]);
            }
            self.message = match packs::delete(&self.home, &name) {
                Ok(()) => format!("Deleted {name}."),
                Err(e) => format!("{e:#}"),
            };
            self.editor = None;
            self.refresh();
            return Action::None;
        }
        if self.naming.is_some() {
            return self.naming_key(key.code);
        }
        self.message.clear();
        if self.tab == ADD
            && let Some(action) = self.add_key(key.code)
        {
            return action;
        }
        let gw = |args: &[&str]| Action::Gw(args.iter().map(|s| s.to_string()).collect());
        match (self.tab, key.code) {
            (_, KeyCode::Char('q') | KeyCode::Esc) => return Action::Quit,
            (_, KeyCode::Tab | KeyCode::Right) => self.go((self.tab + 1) % TABS.len()),
            (_, KeyCode::BackTab | KeyCode::Left) => {
                self.go((self.tab + TABS.len() - 1) % TABS.len())
            }
            (_, KeyCode::Char(c @ '1'..='5')) => self.go(c as usize - '1' as usize),
            (_, KeyCode::Down | KeyCode::Char('j')) => {
                self.select(self.list.selected().map_or(0, |i| i + 1));
            }
            (_, KeyCode::Up | KeyCode::Char('k')) => {
                self.select(self.list.selected().unwrap_or(0).saturating_sub(1));
            }
            (_, KeyCode::Char('r')) => self.refresh(),

            (SERVERS, KeyCode::Char('c')) => {
                let editor = Editor::open(&self.home.config(), "config.toml", "");
                self.editor = Some(editor.check(|text| Config::parse(text).map(drop)));
                self.editing = true;
            }
            (SERVERS, KeyCode::Char(c @ ('a' | 'i' | 's'))) => {
                let Some(server) = self.selected(&self.servers) else {
                    return Action::None;
                };
                if !server.enabled {
                    self.message = format!("{} is disabled; press c to edit the config", server.id);
                    return Action::None;
                }
                let verb = match c {
                    'a' => "auth",
                    'i' => "index",
                    _ => "stop",
                };
                return gw(&[verb, &server.id]);
            }

            (SECRETS, KeyCode::Char('v')) if !Vault::exists(&self.home) => {
                return gw(&["setup", "--no-agents"]);
            }
            (SECRETS | SKILLS, KeyCode::Char('n')) => self.naming = Some(String::new()),
            (SECRETS, KeyCode::Enter) => {
                if let Some(name) = self.secrets.as_ref().ok().and_then(|s| self.selected(s)) {
                    return gw(&["secret", "set", name]);
                }
            }
            (SECRETS, KeyCode::Char('d')) => {
                self.deleting = self
                    .secrets
                    .as_ref()
                    .ok()
                    .and_then(|s| self.selected(s))
                    .cloned();
            }
            (SKILLS, KeyCode::Char('d')) => {
                self.deleting = match self.selected(&self.skills) {
                    Some(SkillRow::Skill(s) | SkillRow::Notes { skill: Some(s), .. }) => {
                        Some(s.name.clone())
                    }
                    _ => None,
                };
            }
            (SKILLS, KeyCode::Enter) => match self.selected(&self.skills) {
                Some(SkillRow::Missing(name)) => return gw(&["skills", "add", name]),
                _ => self.editing = self.editor.is_some(),
            },
            _ => {}
        }
        Action::None
    }

    fn select(&mut self, i: usize) {
        self.list.select(Some(i.min(self.len().saturating_sub(1))));
        self.show_selected();
    }

    fn editing_key(&mut self, key: KeyEvent) {
        let ctrl = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER);
        match key.code {
            KeyCode::Esc => drop(self.stop_editing()),
            KeyCode::Char('s') if ctrl => {
                self.unsaved = false;
                let saved = self.editor.as_mut().map_or(Ok(()), Editor::save);
                self.message = match saved {
                    Ok(()) => "Saved.".into(),
                    Err(e) => format!("Not saved: {e:#}."),
                };
            }
            _ => {
                self.unsaved = false;
                self.message.clear();
                if let Some(editor) = &mut self.editor {
                    editor.key(key);
                }
            }
        }
    }

    fn paste(&mut self, text: &str) {
        let line = text.lines().next().unwrap_or_default().trim();
        if self.editing {
            if let Some(editor) = &mut self.editor {
                editor.paste(text);
            }
        } else if let Some(name) = &mut self.naming {
            name.push_str(line);
        } else if self.tab == ADD {
            self.query.push_str(line);
            self.found = catalog::search(&self.query);
            self.list.select(Some(0));
        }
    }

    fn mouse(&mut self, event: MouseEvent) -> Action {
        let at = Position {
            x: event.column,
            y: event.row,
        };
        let on_text = self.editor.as_ref().is_some_and(|e| e.contains(at.x, at.y));
        let on_list = self.list_area.contains(at);
        match event.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if on_list && !self.editing => {
                let i = self.list.selected().unwrap_or(0);
                self.select(match event.kind {
                    MouseEventKind::ScrollUp => i.saturating_sub(1),
                    _ => i + 1,
                });
            }
            MouseEventKind::Down(MouseButton::Left) if !on_text => {
                let tab = (at.y == 0).then(|| tab_at(at.x)).flatten();
                let row = on_list.then(|| usize::from(at.y - self.list_area.y));
                let row = row
                    .map(|r| r + self.list.offset())
                    .filter(|r| *r < self.len());
                if tab.is_none() && row.is_none() {
                    return Action::None;
                }
                (self.naming, self.deleting) = (None, None);
                if self.editing && !self.stop_editing() {
                    return Action::None;
                }
                self.message.clear();
                if let Some(tab) = tab {
                    self.go(tab);
                } else if let Some(row) = row {
                    // Clicking it once more opens it.
                    let again = self.list.selected() == Some(row);
                    self.select(row);
                    if again && matches!(self.tab, ADD | SKILLS) {
                        return self.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    }
                }
            }
            _ if self.editing || on_text => {
                if matches!(event.kind, MouseEventKind::Down(_)) {
                    (self.naming, self.deleting) = (None, None);
                    self.editing = true;
                    self.message.clear();
                }
                if let Some(editor) = &mut self.editor {
                    editor.mouse(event);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// Typing in the Add tab searches. `None`: not a key for searching.
    fn add_key(&mut self, code: KeyCode) -> Option<Action> {
        match code {
            KeyCode::Char(c) => self.query.push(c),
            KeyCode::Backspace => {
                self.query.pop();
            }
            KeyCode::Esc if !self.query.is_empty() => self.query.clear(),
            KeyCode::Enter => {
                let url = self.query.trim();
                let target = match self.selected(&self.found) {
                    _ if url.starts_with("https://") => url.to_owned(),
                    Some((name, _)) => name.clone(),
                    None => return Some(Action::None),
                };
                return Some(Action::Gw(vec!["add".into(), target]));
            }
            _ => return None,
        }
        self.found = catalog::search(&self.query);
        self.list.select(Some(0));
        Some(Action::None)
    }

    fn naming_key(&mut self, code: KeyCode) -> Action {
        let Some(name) = &mut self.naming else {
            return Action::None;
        };
        match code {
            KeyCode::Esc => self.naming = None,
            KeyCode::Backspace => {
                name.pop();
            }
            KeyCode::Char(c) => name.push(c),
            KeyCode::Enter => {
                let name = self.naming.take().unwrap_or_default();
                let parts: Vec<&str> = name.split('/').collect();
                let most = if self.tab == SKILLS { 2 } else { 1 };
                if parts.len() > most || !parts.iter().all(|p| valid_id(p)) {
                    self.message = "Names use letters, digits, '-' and '_'.".into();
                } else if self.tab == SECRETS {
                    return Action::Gw(vec!["secret".into(), "set".into(), name]);
                } else if skills::find(&self.home, &name).is_some() {
                    self.message = format!("There is already a skill named {name}.");
                } else {
                    let path = self.home.skills().join(format!("{name}.md"));
                    let mut editor = Editor::open(&path, &name, "");
                    editor.insert(&format!(
                        "---\ndescription: What it's for. Agents see only this line until they need it.\n---\n\n# {name}\n\n"
                    ));
                    self.editor = Some(editor);
                    self.editing = true;
                }
            }
            _ => {}
        }
        Action::None
    }

    fn go(&mut self, tab: usize) {
        self.tab = tab;
        self.editor = None;
        self.list.select(Some(0));
        self.refresh();
    }

    fn rows(&self) -> Vec<Line<'static>> {
        match self.tab {
            SERVERS => self.servers.iter().map(server_line).collect(),
            ADD => self
                .found
                .iter()
                .map(|(name, app)| {
                    Line::from(format!("{name:<14} {}: {}", app.display_title(), app.about))
                })
                .collect(),
            SECRETS => match &self.secrets {
                Ok(names) => names
                    .iter()
                    .map(|n| Line::from(format!("{n:<32} ••••••")))
                    .collect(),
                Err(_) => Vec::new(),
            },
            SKILLS => self.skills.iter().map(SkillRow::line).collect(),
            _ => self.audit.iter().map(audit_line).collect(),
        }
    }

    fn empty_text(&self) -> String {
        match (self.tab, &self.secrets) {
            (SERVERS, _) => "No apps yet. Press tab to add one.".into(),
            (ADD, _) if self.query.starts_with("https://") => {
                "Press enter to add this address.".into()
            }
            (ADD, _) => {
                "Nothing built in by that name. Paste any MCP server's https:// address.".into()
            }
            (SECRETS, Err(e)) => e.clone(),
            (SECRETS, _) => "No secrets. Press n to add one.".into(),
            (SKILLS, _) => "No skills. Press n to write one.".into(),
            _ => "No calls yet.".into(),
        }
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [top, body, bottom] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(frame.area());

        let tabs = Tabs::new(TABS)
            .select(self.tab)
            .highlight_style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD));
        frame.render_widget(tabs, top);

        let title = match self.tab {
            SERVERS => format!(" gw service: {} ", self.service),
            ADD => format!(" Search: {}\u{258f} ", self.query),
            _ => String::new(),
        };
        let block = Block::bordered().title(title);
        let rows = self.rows();
        // A list on the left and what's selected on the right, if there's room.
        let split = self.editor.is_some() || (self.tab == SKILLS && !rows.is_empty());
        let [left, right] = match split {
            false => [body, Rect::ZERO],
            true if body.width < 70 && self.editing => [Rect::ZERO, body],
            true if body.width < 70 => [body, Rect::ZERO],
            true => Layout::horizontal([Constraint::Length(34), Constraint::Min(30)]).areas(body),
        };
        self.list_area = block.inner(left);
        if rows.is_empty() {
            let text = Paragraph::new(self.empty_text()).wrap(Wrap { trim: false });
            frame.render_widget(text.block(block), left);
        } else {
            let list = List::new(rows)
                .block(block)
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
            frame.render_stateful_widget(list, left, &mut self.list);
        }
        if let Some(editor) = &mut self.editor {
            editor.draw(frame, right, self.editing);
        } else if let Some(row) = self.selected(&self.skills).filter(|_| split) {
            let block = Block::bordered().padding(Padding::horizontal(1));
            let text = Paragraph::new(row.about()).wrap(Wrap { trim: false });
            frame.render_widget(text.block(block), right);
        }

        let keys = match self.tab {
            SERVERS => "a sign in · i index · s stop · c edit config",
            ADD => "type to search · enter add",
            SECRETS => "n new · enter change · d delete",
            SKILLS => "enter, or click the text, to edit · n new · d delete",
            _ => "newest first",
        };
        let footer = if let Some(name) = &self.naming {
            let more = match self.tab {
                SKILLS => "app/name for an app's skill, ",
                _ => "",
            };
            format!("Name: {name}▏  ({more}enter to continue, esc to cancel)")
        } else if let Some(name) = &self.deleting {
            format!("Delete {name}? y to delete, any other key to keep it")
        } else if !self.message.is_empty() {
            self.message.clone()
        } else if self.editing {
            "esc done (saves) · ctrl+z undo · ctrl+a select all · ctrl+c/x/v copy, cut, paste"
                .into()
        } else {
            format!("{keys} · tab switch · r refresh · q quit")
        };
        frame.render_widget(Paragraph::new(footer), bottom);
    }
}

/// Which tab is drawn at this column: names with a space around, and a line between.
fn tab_at(x: u16) -> Option<usize> {
    let mut left = 0;
    for (i, name) in TABS.iter().enumerate() {
        let right = left + name.len() as u16 + 2;
        if (left..right).contains(&x) {
            return Some(i);
        }
        left = right + 1;
    }
    None
}

fn server_line(s: &ServerRow) -> Line<'static> {
    let tools = s
        .tools
        .map_or("not indexed".into(), |n| format!("{n} tools"));
    let skills = match s.skills {
        0 => String::new(),
        1 => "1 skill".into(),
        n => format!("{n} skills"),
    };
    let style = match (s.enabled, s.running) {
        (false, _) => Style::new().fg(Color::DarkGray),
        (true, true) => Style::new().fg(Color::Green),
        (true, false) => Style::new(),
    };
    let mut line = Line::styled(
        format!("{:<24} {:<12} {tools:<14} {skills:<10}", s.id, s.state),
        style,
    );
    if let Some(problem) = &s.problem {
        line.push_span(Span::styled(
            format!("not ready: {problem}"),
            Style::new().fg(Color::Yellow),
        ));
    }
    line
}

fn audit_line(e: &audit::Entry) -> Line<'static> {
    let style = match e.result.as_str() {
        "ok" => Style::new(),
        "error" => Style::new().fg(Color::Red),
        _ => Style::new().fg(Color::Yellow),
    };
    let ago = ago(audit::now().saturating_sub(e.at));
    let text = format!(
        "{ago:>9}  {:<10} {:<40} {:>6}ms  {}",
        e.result, e.tool, e.ms, e.client
    );
    Line::styled(text, style)
}

fn ago(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s ago"),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn press(app: &mut App, code: KeyCode) -> Action {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn screen(app: &mut App) -> String {
        let mut t = Terminal::new(TestBackend::new(90, 12)).unwrap();
        t.draw(|f| app.draw(f)).unwrap();
        t.backend().to_string()
    }

    #[test]
    fn tabs_and_actions() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        home.ensure().unwrap();
        std::fs::create_dir_all(home.skills()).unwrap();
        std::fs::write(home.skills().join("gmail.md"), "x").unwrap();
        std::fs::write(
            home.config(),
            "[servers.gmail-work]\ncommand=\"x\"\n[servers.zoff]\ncommand=\"x\"\nenabled=false",
        )
        .unwrap();
        let mut app = App::new(home);

        let s = screen(&mut app);
        assert!(s.contains("gmail-work") && s.contains("not indexed"), "{s}");
        assert!(
            matches!(press(&mut app, KeyCode::Char('a')), Action::Gw(a) if a == ["auth", "gmail-work"])
        );
        press(&mut app, KeyCode::Down);
        assert!(matches!(press(&mut app, KeyCode::Char('a')), Action::None));
        assert!(screen(&mut app).contains("zoff is disabled"));

        // Adding: search by name, or paste an address.
        press(&mut app, KeyCode::Tab);
        assert!(screen(&mut app).contains("airtable"));
        for c in "ticktick".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert!(screen(&mut app).contains("Search: ticktick"));
        assert!(
            matches!(press(&mut app, KeyCode::Enter), Action::Gw(a) if a == ["add", "ticktick"])
        );
        press(&mut app, KeyCode::Esc);
        for c in "https://x.com/mcp".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert!(
            matches!(press(&mut app, KeyCode::Enter), Action::Gw(a) if a == ["add", "https://x.com/mcp"])
        );

        press(&mut app, KeyCode::Tab);
        assert!(screen(&mut app).contains("set up yet"));
        press(&mut app, KeyCode::Char('n'));
        for c in "a b".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert!(matches!(press(&mut app, KeyCode::Enter), Action::None));
        assert!(screen(&mut app).contains("Names use"));

        press(&mut app, KeyCode::Char('4'));
        assert!(screen(&mut app).contains("gmail"));
        press(&mut app, KeyCode::Char('5'));
        assert!(screen(&mut app).contains("No calls yet"));
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::Quit));
    }

    fn click(app: &mut App, x: u16, y: u16) -> Action {
        let event = |kind| MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        screen(app); // clicks land on what was drawn
        let action = app.mouse(event(MouseEventKind::Down(MouseButton::Left)));
        app.mouse(event(MouseEventKind::Up(MouseButton::Left)));
        action
    }

    fn type_in(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    #[test]
    fn skills_are_edited_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        home.ensure().unwrap();
        std::fs::create_dir_all(home.skills().join("notion")).unwrap();
        let file = |name: &str| home.skills().join(name);
        std::fs::write(file("notion/plan.md"), "Plan things.\n").unwrap();
        std::fs::write(file("brief.md"), "Be brief.\n").unwrap();
        let config = "[servers.notion]\nurl=\"https://a.com\"\n";
        std::fs::write(home.config(), config).unwrap();
        let mut app = App::new(home.clone());

        // By mouse: the tab, a skill (shown at once), its text.
        assert_eq!(tab_at(1), Some(0));
        let column = TABS[..SKILLS].iter().map(|t| t.len() + 3).sum::<usize>() + 1;
        click(&mut app, column as u16, 0);
        let s = screen(&mut app);
        assert!(
            s.contains("no notes yet") && s.contains("  plan") && s.contains("+ add"),
            "{s}"
        );
        click(&mut app, 4, 3);
        assert!(screen(&mut app).contains("Plan things.") && !app.editing);
        click(&mut app, 80, 2);
        assert!(app.editing, "{}", screen(&mut app));
        type_in(&mut app, " q1 tab");
        press(&mut app, KeyCode::Esc);
        let read = |name: &str| std::fs::read_to_string(file(name)).unwrap();
        assert_eq!(read("notion/plan.md"), "Plan things. q1 tab\n");
        assert!(!app.editing);

        // Notes on an app start empty; moving to another skill saves them.
        click(&mut app, 4, 2);
        assert!(screen(&mut app).contains("How do you like"));
        press(&mut app, KeyCode::Enter);
        type_in(&mut app, "Politely");
        click(&mut app, 4, 3);
        assert_eq!(read("notion.md"), "Politely\n");
        assert!(!app.editing && screen(&mut app).contains("Plan things."));

        // One that isn't here yet is added by enter, not edited.
        click(&mut app, 4, 4);
        assert!(screen(&mut app).contains("makers of notion"));
        let action = press(&mut app, KeyCode::Enter);
        assert!(
            matches!(&action, Action::Gw(a) if a[..2] == ["skills", "add"] && a[2].starts_with("notion/"))
        );

        // A new one, then away with it.
        press(&mut app, KeyCode::Char('n'));
        type_in(&mut app, "notion/mine");
        press(&mut app, KeyCode::Enter);
        app.paste("Do\nthis");
        press(&mut app, KeyCode::Esc);
        assert!(read("notion/mine.md").ends_with("# notion/mine\n\nDo\nthis\n"));
        assert!(screen(&mut app).contains("this"));
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('y'));
        assert!(!file("notion/mine.md").exists());

        // The config, which must stay valid.
        press(&mut app, KeyCode::Char('1'));
        press(&mut app, KeyCode::Char('c'));
        type_in(&mut app, "oops ");
        press(&mut app, KeyCode::Esc);
        assert!(app.editing && screen(&mut app).contains("Not saved"));
        press(&mut app, KeyCode::Esc);
        assert!(!app.editing && app.editor.is_none());
        assert_eq!(std::fs::read_to_string(home.config()).unwrap(), config);
    }
}
