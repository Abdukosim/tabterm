//! A login script answers the prompts that come after SSH has connected, for
//! example the menu of a bastion host ("Type to search or select one:").
//!
//! Steps run in order. A step waits for its `expect` text in the output that
//! came after the previous step, then sends its text and Enter. Because only
//! the current step is watched, a later prompt (a "Password:" that is asked
//! before the menu) cannot trigger a step too early. The values, passwords
//! included, live only in memory, are wiped when the script ends, and go to
//! this one terminal and nowhere else.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

/// The last output kept for matching, in characters.
const TAIL: usize = 4096;

pub struct Step {
    /// Text to wait for; compared without regard to case.
    pub expect: String,
    /// What to send (then Enter), with the values already filled in.
    pub send: Zeroizing<String>,
    /// Pause before sending, so the other side can switch echo off.
    pub delay: Duration,
    /// The text is a password: it is never written to the connection log.
    pub secret: bool,
    /// May be missing: skipped when the text of the step after it appears.
    pub optional: bool,
    /// Must also be in the output since the last step, else `otherwise` is sent.
    pub require: String,
    pub otherwise: Zeroizing<String>,
}

pub struct LoginScript {
    steps: VecDeque<Step>,
    tail: String,
    deadline: Instant,
    cleaner: Cleaner,
    skipped: Vec<String>,
    otp: Option<crate::totp::Totp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    None,
    Escape,
    /// `ESC [ ...` until a letter.
    Csi,
    /// `ESC ] ...` until BEL or `ESC \`.
    Osc,
    OscEscape,
}

/// Turns terminal output into plain text: colour and title codes and most
/// control characters are dropped.
pub struct Cleaner {
    skip: Skip,
}

impl Default for Cleaner {
    fn default() -> Self {
        Self { skip: Skip::None }
    }
}

impl Cleaner {
    pub fn push(&mut self, bytes: &[u8], out: &mut String) {
        for c in String::from_utf8_lossy(bytes).chars() {
            match self.skip {
                Skip::None => match c {
                    '\u{1b}' => self.skip = Skip::Escape,
                    '\r' => {}
                    c if c.is_control() && c != '\n' && c != '\t' => {}
                    c => out.push(c),
                },
                Skip::Escape => {
                    self.skip = match c {
                        '[' => Skip::Csi,
                        ']' => Skip::Osc,
                        _ => Skip::None,
                    }
                }
                Skip::Csi => {
                    if c.is_ascii_alphabetic() || c == '~' || c == '@' {
                        self.skip = Skip::None;
                    }
                }
                Skip::Osc => match c {
                    '\u{7}' => self.skip = Skip::None,
                    '\u{1b}' => self.skip = Skip::OscEscape,
                    _ => {}
                },
                Skip::OscEscape => self.skip = Skip::None,
            }
        }
    }
}

impl LoginScript {
    pub fn new(steps: Vec<Step>, timeout: Duration) -> Self {
        Self {
            steps: steps.into(),
            tail: String::new(),
            deadline: Instant::now() + timeout,
            cleaner: Cleaner::default(),
            skipped: Vec::new(),
            otp: None,
        }
    }

    /// The generator for steps that send `{otp}`.
    pub fn set_otp(&mut self, otp: Option<crate::totp::Totp>) {
        self.otp = otp;
    }

    /// The one-time code for a step that sends `{otp}`.
    pub fn otp_code(&self) -> Option<zeroize::Zeroizing<String>> {
        self.otp.as_ref().map(crate::totp::Totp::now)
    }

    /// What the next step waits for, if the script is not over.
    pub fn expected(&self) -> Option<&str> {
        self.steps.front().map(|s| s.expect.as_str())
    }

    /// Finished, or out of time.
    pub fn is_over(&self) -> bool {
        self.steps.is_empty() || Instant::now() > self.deadline
    }

    /// Takes new output. When it completes the current step, returns the step
    /// to send.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<Step> {
        if self.is_over() {
            self.steps.clear();
            return None;
        }
        self.append(bytes);
        self.skip_optional();
        let expect = self.steps.front()?.expect.to_lowercase();
        if self.tail.to_lowercase().contains(&expect) {
            let lower = self.tail.to_lowercase();
            // Output after this point belongs to the next step.
            self.tail.clear();
            let mut step = self.steps.pop_front()?;
            if !step.require.is_empty() && !lower.contains(&step.require.to_lowercase()) {
                step.send = std::mem::take(&mut step.otherwise);
            }
            return Some(step);
        }
        None
    }

    /// Steps that were skipped since the last call, for the log.
    pub fn take_skipped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.skipped)
    }

    fn skip_optional(&mut self) {
        loop {
            let tail = self.tail.to_lowercase();
            let skip = match self.steps.front() {
                Some(a) if a.optional && !tail.contains(&a.expect.to_lowercase()) => {
                    // A later prompt came first: up to the first step that must happen.
                    let mut later = false;
                    for step in self.steps.iter().skip(1) {
                        if tail.contains(&step.expect.to_lowercase()) {
                            later = true;
                            break;
                        }
                        if !step.optional {
                            break;
                        }
                    }
                    later
                }
                _ => false,
            };
            if !skip {
                break;
            }
            if let Some(step) = self.steps.pop_front() {
                self.skipped.push(step.expect);
            }
        }
    }

    fn append(&mut self, bytes: &[u8]) {
        self.cleaner.push(bytes, &mut self.tail);
        let extra = self.tail.chars().count().saturating_sub(TAIL);
        if extra > 0 {
            let cut = self
                .tail
                .char_indices()
                .nth(extra)
                .map_or(self.tail.len(), |(i, _)| i);
            self.tail.drain(..cut);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(expect: &str, send: &str) -> Step {
        Step {
            expect: expect.into(),
            send: Zeroizing::new(send.into()),
            delay: Duration::ZERO,
            secret: false,
            optional: false,
            require: String::new(),
            otherwise: Zeroizing::default(),
        }
    }

    fn script() -> LoginScript {
        LoginScript::new(
            vec![
                step("select one:", "10.0.0.5"),
                step("Username:", "root"),
                step("Password:", "secret"),
            ],
            Duration::from_secs(60),
        )
    }

    #[test]
    fn steps_run_in_order() {
        let mut s = script();
        assert!(s.feed(b"Type to search or select").is_none());
        let first = s.feed(b" one: ").unwrap();
        assert_eq!(first.send.as_str(), "10.0.0.5");
        assert_eq!(s.feed(b"\r\nUsername: ").unwrap().send.as_str(), "root");
        assert_eq!(s.feed(b"Password: ").unwrap().send.as_str(), "secret");
        assert!(s.is_over());
    }

    #[test]
    fn an_early_password_prompt_does_not_fire_a_later_step() {
        // The login of the bastion itself asks for a password first.
        let mut s = script();
        assert!(s.feed(b"user@bastion's password: ").is_none());
        assert!(s.feed(b"Username: Password: ").is_none());
        assert!(s.feed(b"select one: ").is_some());
    }

    #[test]
    fn a_missing_optional_step_is_skipped() {
        let mut s = LoginScript::new(
            vec![
                Step {
                    optional: true,
                    ..step("select one:", "M")
                },
                step("Username:", "root"),
            ],
            Duration::from_secs(60),
        );
        assert_eq!(s.feed(b"Username: ").unwrap().send.as_str(), "root");
        assert_eq!(s.take_skipped(), vec!["select one:".to_string()]);
    }

    #[test]
    fn an_account_menu_picks_the_user_or_manual_login() {
        let menu = |user: &str| {
            LoginScript::new(
                vec![
                    step("select one:", "10.0.0.5"),
                    Step {
                        optional: true,
                        require: user.into(),
                        otherwise: Zeroizing::new("M".into()),
                        ..step("select one:", user)
                    },
                    step("Username:", "root"),
                ],
                Duration::from_secs(60),
            )
        };
        let text =
            b"Multiple user selection found;\nM <Manual Login>\n1 root (Vault)\nselect one: ";
        let mut s = menu("root");
        assert!(s.feed(b"select one: ").is_some());
        assert_eq!(s.feed(text).unwrap().send.as_str(), "root");
        let mut s = menu("admin");
        s.feed(b"select one: ");
        assert_eq!(s.feed(text).unwrap().send.as_str(), "M");
        // No menu at all: the step is skipped.
        let mut s = menu("root");
        s.feed(b"select one: ");
        assert_eq!(s.feed(b"Username: ").unwrap().send.as_str(), "root");
    }

    #[test]
    fn colour_codes_are_skipped() {
        let mut s = script();
        let step = s
            .feed(b"\x1b[1;32mSelect\x1b[0m \x1b]0;title\x07One:")
            .unwrap();
        assert_eq!(step.expect, "select one:");
    }

    #[test]
    fn out_of_time_stops() {
        let mut s = LoginScript::new(vec![step("x", "y")], Duration::ZERO);
        std::thread::sleep(Duration::from_millis(5));
        assert!(s.feed(b"x").is_none());
        assert!(s.is_over());
    }

    #[test]
    fn the_otp_step_asks_for_a_code_only_with_a_secret() {
        let mut script =
            LoginScript::new(vec![step("Enter token", "{otp}")], Duration::from_secs(5));
        assert!(script.otp_code().is_none());
        let sent = script.feed(b"Enter token:").unwrap();
        assert_eq!(sent.send.as_str(), "{otp}");
        let mut script = LoginScript::new(vec![], Duration::from_secs(5));
        script.set_otp(crate::totp::Totp::new(
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
            "",
            "",
            "",
        ));
        let code = script.otp_code().unwrap();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
    }
}
