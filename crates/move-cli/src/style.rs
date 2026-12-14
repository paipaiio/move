//! Terminal colors that switch off when output is not a terminal (piped, redirected to a
//! file) or when `NO_COLOR` is set, so saved logs never contain raw escape codes.

use std::fmt;
use std::io::IsTerminal;
use std::sync::OnceLock;

static ENABLED: OnceLock<bool> = OnceLock::new();

/// Whether stdout is an interactive terminal (not piped, redirected or captured by CI).
pub fn stdout_is_terminal() -> bool {
    std::io::stdout().is_terminal()
}

/// Makes text safe to print: control characters (escape sequences, carriage returns, ...)
/// are shown escaped instead of being interpreted by the terminal.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

fn enabled() -> bool {
    *ENABLED
        .get_or_init(|| std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal())
}

pub struct Styled<T> {
    inner: T,
    code: &'static str,
}

impl<T: fmt::Display> Styled<T> {
    fn render(&self, f: &mut fmt::Formatter<'_>, color: bool) -> fmt::Result {
        if color {
            write!(f, "\x1b[{}m", self.code)?;
            self.inner.fmt(f)?;
            f.write_str("\x1b[0m")
        } else {
            self.inner.fmt(f)
        }
    }
}

impl<T: fmt::Display> fmt::Display for Styled<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.render(f, enabled())
    }
}

pub trait Paint: fmt::Display {
    fn paint(&self, code: &'static str) -> Styled<&Self> {
        Styled { inner: self, code }
    }
    fn bold(&self) -> Styled<&Self> {
        self.paint("1")
    }
    fn dimmed(&self) -> Styled<&Self> {
        self.paint("2")
    }
    fn red(&self) -> Styled<&Self> {
        self.paint("31")
    }
    fn green(&self) -> Styled<&Self> {
        self.paint("32")
    }
    fn yellow(&self) -> Styled<&Self> {
        self.paint("33")
    }
    fn cyan(&self) -> Styled<&Self> {
        self.paint("36")
    }
}

impl<T: fmt::Display + ?Sized> Paint for T {}

#[cfg(test)]
mod tests {
    use super::*;

    struct With<'a, T>(&'a Styled<T>, bool);
    impl<T: fmt::Display> fmt::Display for With<'_, T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.render(f, self.1)
        }
    }

    #[test]
    fn printable_escapes_control_characters() {
        assert_eq!(
            printable("curl x\r\x1b[2Kecho safe"),
            "curl x\\r\\u{1b}[2Kecho safe"
        );
        assert_eq!(printable("brew install git"), "brew install git");
    }

    #[test]
    fn no_escape_codes_when_color_is_off_and_padding_still_applies() {
        let s = "ab".green();
        assert_eq!(format!("{:<5}|", With(&s, false)), "ab   |");
        assert_eq!(format!("{}", With(&s, true)), "\x1b[32mab\x1b[0m");
    }
}
