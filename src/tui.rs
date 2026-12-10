//! `gw tui`: your apps, adding more, secrets, skills and the call log.
//!
//! Anything that needs a prompt, a browser or an editor leaves the TUI, runs the same
//! `gw` command you would type, and comes back.

use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, List, ListState, Paragraph, Tabs};
use ratatui::{DefaultTerminal, Frame};

use crate::audit;
use crate::config::valid_id;
use crate::home::GwHome;
use crate::manage::{self, ServerRow};
use crate::vault::Vault;
use crate::{catalog, keystore, passphrase, skills};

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
    skills: Vec<String>,
    audit: Vec<audit::Entry>,
    /// What's typed in the Add tab, and the apps it finds.
    query: String,
    found: Vec<(String, catalog::App)>,
    message: String,
    /// Asking for the name of a new secret or skill.
    naming: Option<String>,
    /// Secret waiting for a yes/no.
    deleting: Option<String>,
}

/// What a key press asks the main loop to do.
enum Action {
    None,
    Quit,
    /// Leave the TUI, run `gw <args>`, come back.
    Gw(Vec<String>),
    Edit(std::path::PathBuf),
}

pub fn run(home: &GwHome) -> Result<()> {
    // Unlock first, while prompting is still easy.
    if Vault::exists(home) {
        let keys = keystore::default_store()?;
        Vault::open(home, keys.as_ref(), passphrase::existing)?;
    }
    let mut app = App::new(home.clone());
    let mut terminal = ratatui::init();
    let result = app.main_loop(&mut terminal);
    ratatui::restore();
    result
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
        self.skills = skills::names(&self.home);
        self.audit = audit::recent(&self.home, 200);
        let last = self.len().saturating_sub(1);
        self.list
            .select(Some(self.list.selected().unwrap_or(0).min(last)));
    }

    fn secret_names(&self) -> Result<Vec<String>> {
        if !Vault::exists(&self.home) {
            anyhow::bail!("gw isn't set up yet. Press v to set it up.");
        }
        let keys = keystore::default_store()?;
        let vault = Vault::open(&self.home, keys.as_ref(), passphrase::without_prompt)?;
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
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match self.key(key) {
                Action::None => {}
                Action::Quit => return Ok(()),
                Action::Gw(args) => {
                    let mut cmd = Command::new(std::env::current_exe()?);
                    cmd.args(args).env("GW_HOME", self.home.root());
                    self.leave_and_run(terminal, cmd, true);
                }
                Action::Edit(path) => {
                    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".into());
                    // $EDITOR may hold arguments, as in `code --wait`.
                    let mut cmd = Command::new("/bin/sh");
                    cmd.args(["-c", "exec $0 \"$1\"", &editor]).arg(path);
                    self.leave_and_run(terminal, cmd, false);
                }
            }
        }
    }

    fn leave_and_run(&mut self, terminal: &mut DefaultTerminal, mut cmd: Command, pause: bool) {
        ratatui::restore();
        let result = cmd.status().context("could not run it");
        if pause {
            println!("\nPress Enter to go back.");
            let _ = std::io::stdin().read_line(&mut String::new());
        }
        *terminal = ratatui::init();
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
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Char('c') => Action::Quit,
                _ => Action::None,
            };
        }
        if let Some(name) = self.deleting.take() {
            return match key.code {
                KeyCode::Char('y') => Action::Gw(vec!["secret".into(), "rm".into(), name]),
                _ => Action::None,
            };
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
                let next = self.list.selected().map_or(0, |i| i + 1);
                self.list
                    .select(Some(next.min(self.len().saturating_sub(1))));
            }
            (_, KeyCode::Up | KeyCode::Char('k')) => self.list.select_previous(),
            (_, KeyCode::Char('r')) => self.refresh(),

            (SERVERS, KeyCode::Char('c')) => return Action::Edit(self.home.config()),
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
            (SECRETS, KeyCode::Char('v')) => return gw(&["vault", "unlock"]),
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
            (SKILLS, KeyCode::Enter) => {
                if let Some(name) = self.selected(&self.skills) {
                    return Action::Edit(self.home.skills().join(format!("{name}.md")));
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
                if !valid_id(&name) {
                    self.message = "Names use letters, digits, '-' and '_'.".into();
                } else if self.tab == SECRETS {
                    return Action::Gw(vec!["secret".into(), "set".into(), name]);
                } else {
                    let _ = std::fs::create_dir_all(self.home.skills());
                    return Action::Edit(self.home.skills().join(format!("{name}.md")));
                }
            }
            _ => {}
        }
        Action::None
    }

    fn go(&mut self, tab: usize) {
        self.tab = tab;
        self.list.select(Some(0));
        self.refresh();
    }

    fn rows(&self) -> Vec<Line<'static>> {
        match self.tab {
            SERVERS => self.servers.iter().map(server_line).collect(),
            ADD => self
                .found
                .iter()
                .map(|(name, app)| Line::from(format!("{name:<14} {}: {}", app.title, app.about)))
                .collect(),
            SECRETS => match &self.secrets {
                Ok(names) => names
                    .iter()
                    .map(|n| Line::from(format!("{n:<32} ••••••")))
                    .collect(),
                Err(_) => Vec::new(),
            },
            SKILLS => self.skills.iter().map(|n| Line::from(n.clone())).collect(),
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
            ADD => format!(" Search: {}\u{258f} ", self.query),
            _ => format!(" gw service: {} ", self.service),
        };
        let block = Block::bordered().title(title);
        let rows = self.rows();
        if rows.is_empty() {
            frame.render_widget(Paragraph::new(self.empty_text()).block(block), body);
        } else {
            let list = List::new(rows)
                .block(block)
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
            frame.render_stateful_widget(list, body, &mut self.list);
        }

        let keys = match self.tab {
            SERVERS => "a sign in · i index · s stop · c edit config",
            ADD => "type to search · enter add",
            SECRETS => "n new · enter change · d delete · v unlock",
            SKILLS => "n new · enter edit",
            _ => "newest first",
        };
        let footer = if let Some(name) = &self.naming {
            format!("Name: {name}▏  (enter to continue, esc to cancel)")
        } else if let Some(name) = &self.deleting {
            format!("Delete secret {name}? y to delete, any other key to keep it")
        } else if !self.message.is_empty() {
            self.message.clone()
        } else {
            format!("{keys} · tab switch · r refresh · q quit")
        };
        frame.render_widget(Paragraph::new(footer), bottom);
    }
}

fn server_line(s: &ServerRow) -> Line<'static> {
    let tools = s
        .tools
        .map_or("not indexed".into(), |n| format!("{n} tools"));
    let skill = s.skill.as_deref().unwrap_or("no skill");
    let style = match (s.enabled, s.running) {
        (false, _) => Style::new().fg(Color::DarkGray),
        (true, true) => Style::new().fg(Color::Green),
        (true, false) => Style::new(),
    };
    Line::styled(
        format!("{:<24} {:<12} {tools:<14} {skill}", s.id, s.state),
        style,
    )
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
        assert!(
            matches!(press(&mut app, KeyCode::Enter), Action::Edit(p) if p.ends_with("skills/gmail.md"))
        );
        press(&mut app, KeyCode::Char('5'));
        assert!(screen(&mut app).contains("No calls yet"));
        assert!(matches!(press(&mut app, KeyCode::Char('q')), Action::Quit));
    }
}
