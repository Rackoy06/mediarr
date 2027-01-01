//! `mediarr admin create` and `reset-password`, typed at a terminal (ADR-005, ADR-007).

use std::{
    error::Error,
    io::{self, IsTerminal, Write},
    path::Path,
};

use crossterm::terminal;
use zeroize::Zeroizing;

use crate::bootstrap;
use crate::{
    accounts::{self, MAX_INPUT_BYTES, Rejected},
    blocklist::{self, BlocklistError, Coverage},
    storage::{self, Administrator, ChangeError, CreateError, Store},
};

/// One entry, held in a buffer that is wiped and never grows.
pub struct Entry {
    pub text: Zeroizing<String>,
    /// More was typed than fits. The text is then incomplete and must not be used.
    pub overflowed: bool,
    /// A typed character could not be decoded. The text must not be used either.
    pub garbled: bool,
    /// The first half of a UTF-16 pair, waiting for the second.
    high: Option<u16>,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    More,
    Done,
    Cancel,
}

impl Entry {
    fn new() -> Self {
        Self {
            text: Zeroizing::new(String::with_capacity(MAX_INPUT_BYTES)),
            overflowed: false,
            garbled: false,
            high: None,
        }
    }

    fn push(&mut self, character: char) {
        if self.overflowed || self.text.len() + character.len_utf8() > MAX_INPUT_BYTES {
            self.overflowed = true;
        } else {
            self.text.push(character);
        }
    }

    /// Acts on one character as a terminal in raw mode delivers it.
    fn character(&mut self, character: char) -> Step {
        match character {
            '\r' | '\n' => return Step::Done,
            // Ctrl+C, Ctrl+D and Escape.
            '\u{3}' | '\u{4}' | '\u{1b}' => return Step::Cancel,
            '\u{8}' | '\u{7f}' => {
                self.text.pop();
            }
            // Keys such as the arrows carry no character.
            '\0' => {}
            // Other control characters are kept, so that the rules refuse them.
            other => self.push(other),
        }
        Step::More
    }

    /// Acts on one UTF-16 code unit, which is how a Windows console sends text.
    #[cfg(any(windows, test))]
    fn unit(&mut self, unit: u16) -> Step {
        // Releases and modifier keys carry zero and must not split a pair.
        if unit == 0 {
            return Step::More;
        }
        if let Some(high) = self.high.take() {
            if let Some(Ok(character)) = char::decode_utf16([high, unit]).next()
                && (0xDC00..=0xDFFF).contains(&unit)
            {
                return self.character(character);
            }
            self.garbled = true;
        }
        match unit {
            0xD800..=0xDBFF => self.high = Some(unit),
            0xDC00..=0xDFFF => self.garbled = true,
            _ => match char::from_u32(unit.into()) {
                Some(character) => return self.character(character),
                None => self.garbled = true,
            },
        }
        Step::More
    }
}

/// Where entries come from. The command uses the terminal.
pub trait Prompt {
    /// Returns `None` if the person cancelled.
    fn entry(&mut self, label: &str, echo: bool) -> io::Result<Option<Entry>>;
}

/// The terminal in raw mode, which turns off echo and delivers Ctrl+C as a key.
/// Dropping restores it.
struct Terminal {
    #[cfg(windows)]
    input: crossterm_winapi::Console,
}

impl Terminal {
    fn new() -> io::Result<Self> {
        #[cfg(windows)]
        let input = crossterm_winapi::Console::from(crossterm_winapi::Handle::current_in_handle()?);
        terminal::enable_raw_mode()?;
        Ok(Self {
            #[cfg(windows)]
            input,
        })
    }

    /// Reads the console records directly: crossterm 0.29 drops characters outside the
    /// Basic Multilingual Plane on Windows, which would silently shorten a password.
    #[cfg(windows)]
    fn step(&mut self, entry: &mut Entry) -> io::Result<Step> {
        const ALT: u16 = 0x12;
        let crossterm_winapi::InputRecord::KeyEvent(key) = self.input.read_single_input_event()?
        else {
            return Ok(Step::More);
        };
        // A character typed as an Alt code arrives when Alt is released.
        if key.key_down || key.virtual_key_code == ALT {
            for _ in 0..key.repeat_count.max(1) {
                let step = entry.unit(key.u_char);
                if step != Step::More {
                    return Ok(step);
                }
            }
        }
        Ok(Step::More)
    }

    #[cfg(not(windows))]
    fn step(&mut self, entry: &mut Entry) -> io::Result<Step> {
        use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
        let Event::Key(key) = event::read()? else {
            return Ok(Step::More);
        };
        if key.kind == KeyEventKind::Release {
            return Ok(Step::More);
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        let character = match key.code {
            KeyCode::Enter => '\r',
            KeyCode::Esc => '\u{1b}',
            KeyCode::Backspace => '\u{8}',
            KeyCode::Tab => '\t',
            KeyCode::Char(c) if control && c.is_ascii_alphabetic() => char::from(c as u8 & 0x1f),
            KeyCode::Char(c) if !control => c,
            _ => '\0',
        };
        Ok(entry.character(character))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

impl Prompt for Terminal {
    fn entry(&mut self, label: &str, echo: bool) -> io::Result<Option<Entry>> {
        let mut output = io::stderr().lock();
        write!(output, "{label}: ")?;
        output.flush()?;
        let mut entry = Entry::new();
        loop {
            let before = entry.text.len();
            match self.step(&mut entry)? {
                Step::Cancel => {
                    write!(output, "\r\n")?;
                    return Ok(None);
                }
                Step::Done => {
                    write!(output, "\r\n")?;
                    entry.garbled |= entry.high.is_some();
                    return Ok(Some(entry));
                }
                Step::More => {}
            }
            // Only the user name is echoed, and only its printable ASCII.
            if echo && entry.text.len() < before {
                write!(output, "\u{8} \u{8}")?;
            }
            let added = (echo && entry.text.len() > before)
                .then(|| entry.text.chars().last())
                .flatten();
            if let Some(c) = added.filter(char::is_ascii_graphic) {
                write!(output, "{c}")?;
            }
            output.flush()?;
        }
    }
}

/// Why a command did not succeed. Never contains anything that was typed. Displayed as
/// a failure of `create`; [`ResetError`] words it for a reset.
#[derive(Debug)]
pub enum AdminError {
    NotATerminal,
    Cancelled,
    Rejected(Rejected),
    Blocklist(BlocklistError),
    Mismatch,
    HashFailed,
    Unreadable,
    Terminal(io::ErrorKind),
    Storage(storage::StorageError),
    Create(CreateError),
    NotConfirmed,
    Change(ChangeError),
}

impl AdminError {
    fn describe(
        &self,
        f: &mut std::fmt::Formatter<'_>,
        command: &str,
        unchanged: &str,
    ) -> std::fmt::Result {
        match self {
            Self::NotATerminal => write!(
                f,
                "`{command}` must be typed at a terminal; it takes no piped or redirected input. {unchanged}"
            ),
            Self::Cancelled => write!(f, "Cancelled. {unchanged}"),
            Self::Rejected(rule) => write!(f, "{rule} {unchanged}"),
            Self::Blocklist(error) => write!(f, "{error} {unchanged}"),
            Self::Mismatch => write!(f, "The two passwords differ. {unchanged}"),
            Self::NotConfirmed => write!(f, "That is not the account's name. {unchanged}"),
            Self::HashFailed => write!(f, "Could not hash the password. {unchanged}"),
            Self::Unreadable => write!(f, "A typed character could not be read. {unchanged}"),
            Self::Terminal(kind) => {
                write!(f, "Could not read from the terminal: {kind}. {unchanged}")
            }
            Self::Storage(error) => write!(f, "{error} {unchanged}"),
            // These say for themselves what happened to the data.
            Self::Create(error) => write!(f, "{error}"),
            Self::Change(error) => write!(f, "{error}"),
        }
    }
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.describe(f, "admin create", "No account was created.")
    }
}

impl Error for AdminError {}

/// Why a password was not reset.
#[derive(Debug)]
pub struct ResetError(pub AdminError);

impl std::fmt::Display for ResetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0
            .describe(f, "admin reset-password", "The password was not changed.")
    }
}

impl Error for ResetError {}

/// The account that was saved, and what its password was checked against.
#[derive(Debug)]
pub struct Saved {
    pub name: String,
    pub coverage: Coverage,
}

fn at_a_terminal() -> Result<(), AdminError> {
    if io::stdin().is_terminal() && io::stderr().is_terminal() {
        Ok(())
    } else {
        Err(AdminError::NotATerminal)
    }
}

fn terminal() -> Result<Terminal, AdminError> {
    Terminal::new().map_err(|error| AdminError::Terminal(error.kind()))
}

/// Creates the first account, asking at the terminal.
pub fn create(directory: &Path) -> Result<Saved, AdminError> {
    // Checked before the database is touched, so a script changes nothing.
    at_a_terminal()?;
    let mut store = open_for_account(directory)?;
    create_with(&mut store, directory, &mut terminal()?)
}

/// Replaces the administrator's password, asking at the terminal. Changes nothing else,
/// and nothing at all unless it gets as far as saving.
pub fn reset_password(directory: &Path) -> Result<Saved, ResetError> {
    at_a_terminal().map_err(ResetError)?;
    let (mut store, administrator) = open_for_reset(directory).map_err(ResetError)?;
    let mut terminal = terminal().map_err(ResetError)?;
    reset_with(&mut store, &administrator, directory, &mut terminal).map_err(ResetError)
}

fn open_for_reset(directory: &Path) -> Result<(Store, Administrator), AdminError> {
    let store = if bootstrap::contained() {
        storage::open_repaired_current(directory)
    } else {
        storage::open_private_current(directory)
    }
    .map_err(AdminError::Storage)?;
    let administrator = store.administrator().map_err(AdminError::Change)?;
    // The name is printed, so it must be one Mediarr could have stored.
    if accounts::username(&administrator.username).as_ref() != Ok(&administrator.username) {
        return Err(AdminError::Change(ChangeError::UnexpectedAccounts));
    }
    Ok((store, administrator))
}

fn open_for_account(directory: &Path) -> Result<Store, AdminError> {
    let store = if bootstrap::contained() {
        storage::open_repaired(directory)
    } else {
        storage::open_private(directory)
    }
    .map_err(AdminError::Storage)?;
    if store.has_account().map_err(AdminError::Storage)? {
        return Err(AdminError::Create(CreateError::Exists));
    }
    Ok(store)
}

fn ask(prompt: &mut dyn Prompt, label: &str, echo: bool) -> Result<Entry, AdminError> {
    prompt
        .entry(label, echo)
        .map_err(|error| AdminError::Terminal(error.kind()))?
        .ok_or(AdminError::Cancelled)
}

/// Asks twice for a password that the rules and the blocklist allow, and hashes it.
fn new_password(
    prompt: &mut dyn Prompt,
    directory: &Path,
    username: &str,
) -> Result<(String, Coverage), AdminError> {
    let password = |prompt: &mut dyn Prompt, label| {
        let entry = ask(prompt, label, false)?;
        if entry.garbled {
            return Err(AdminError::Unreadable);
        }
        if entry.overflowed {
            return Err(AdminError::Rejected(Rejected::TooLong));
        }
        accounts::password(&entry.text, username).map_err(AdminError::Rejected)
    };
    let first = password(prompt, "Password")?;
    let coverage = blocklist::check(directory, &first).map_err(AdminError::Blocklist)?;
    let second = password(prompt, "Password again")?;
    if *first != *second {
        return Err(AdminError::Mismatch);
    }
    let hash = accounts::hash(&first).map_err(|_| AdminError::HashFailed)?;
    Ok((hash, coverage))
}

/// `directory` is the one whose lock the store holds.
fn create_with(
    store: &mut Store,
    directory: &Path,
    prompt: &mut dyn Prompt,
) -> Result<Saved, AdminError> {
    let name = ask(prompt, "User name", true)?;
    if name.garbled {
        return Err(AdminError::Unreadable);
    }
    if name.overflowed {
        return Err(AdminError::Rejected(Rejected::Username));
    }
    let name = accounts::username(&name.text).map_err(AdminError::Rejected)?;
    let (hash, coverage) = new_password(prompt, directory, &name)?;
    store
        .create_first_account(&name, &hash)
        .map_err(AdminError::Create)?;
    Ok(Saved { name, coverage })
}

fn reset_with(
    store: &mut Store,
    administrator: &Administrator,
    directory: &Path,
    prompt: &mut dyn Prompt,
) -> Result<Saved, AdminError> {
    let name = administrator.username.clone();
    let label = format!("Type `{name}` to reset that account's password");
    let typed = ask(prompt, &label, true)?;
    if typed.garbled || typed.overflowed || accounts::username(&typed.text).as_ref() != Ok(&name) {
        return Err(AdminError::NotConfirmed);
    }
    let (hash, coverage) = new_password(prompt, directory, &name)?;
    store
        .replace_password(administrator, &hash)
        .map_err(AdminError::Change)?;
    Ok(Saved { name, coverage })
}

#[cfg(test)]
#[path = "admin_tests.rs"]
mod tests;
