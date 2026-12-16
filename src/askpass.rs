//! The window `ssh` opens (through `SSH_ASKPASS`) when it needs a password,
//! a key passphrase or a host key confirmation and has no terminal.

use std::io::Write;
use std::sync::{Arc, Mutex};

use eframe::egui;
use zeroize::Zeroizing;

type Answer = Arc<Mutex<Option<Zeroizing<String>>>>;

struct Prompt {
    text: String,
    input: Zeroizing<String>,
    secret: bool,
    /// A host key question: buttons instead of typing "yes".
    confirm: bool,
    answer: Answer,
}

impl Prompt {
    fn answer_with(&self, ui: &egui::Ui, text: &str) {
        *self.answer.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Zeroizing::new(text.to_string()));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn host_key(&self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("A new server: do you trust it?").strong());
        egui::ScrollArea::vertical()
            .max_height(110.0)
            .show(ui, |ui| ui.label(&self.text));
        ui.weak(format!(
            "\"Yes\" saves its key in {}",
            crate::ssh::known_hosts_path()
        ));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .button(crate::lang::tr("  Yes, trust and save  "))
                .clicked()
            {
                self.answer_with(ui, "yes");
            }
            if ui.button(crate::lang::tr("  No  ")).clicked() {
                self.answer_with(ui, "no");
            }
            if ui.button(crate::lang::tr("Cancel")).clicked() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

impl eframe::App for Prompt {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.confirm {
            egui::CentralPanel::default().show(ui, |ui| self.host_key(ui));
            return;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(110.0)
                .show(ui, |ui| ui.label(&self.text));
            let field = ui.add(
                egui::TextEdit::singleline(&mut *self.input)
                    .password(self.secret)
                    .desired_width(f32::INFINITY),
            );
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.memory(|m| m.focused().is_none()) && !enter {
                field.request_focus();
            }
            ui.horizontal(|ui| {
                let ok = ui.button(crate::lang::tr("OK")).clicked() || enter;
                let cancel = ui.button(crate::lang::tr("Cancel")).clicked();
                if ok {
                    *self.answer.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(self.input.clone());
                }
                if ok || cancel {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
}

/// In a shell tab stderr is the terminal itself: warnings from the graphics
/// libraries must not appear in the middle of the session.
fn silence_stderr() {
    #[cfg(unix)]
    if let Ok(null) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        use std::os::fd::AsRawFd;
        // SAFETY: both descriptors are open; `dup2` only repoints stderr.
        unsafe { libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO) };
    }
}

/// Returns the process exit code: 0 with the answer on stdout, 1 if cancelled.
pub fn run(text: String) -> i32 {
    silence_stderr();
    let answer: Answer = Arc::default();
    let result = answer.clone();
    // Host key questions expect a visible "yes" or a fingerprint.
    let confirm = text.contains("(yes/no");
    let secret = !confirm;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("tabterm: SSH")
            .with_inner_size([520.0, if confirm { 200.0 } else { 190.0 }])
            .with_always_on_top(),
        ..Default::default()
    };
    let shown = eframe::run_native(
        "tabterm-askpass",
        options,
        Box::new(move |_| {
            Ok(Box::new(Prompt {
                text,
                input: Zeroizing::default(),
                secret,
                confirm,
                answer,
            }))
        }),
    );
    let answer = result.lock().unwrap_or_else(|e| e.into_inner()).take();
    match (shown, answer) {
        (Ok(()), Some(answer)) => {
            let mut out = std::io::stdout();
            let written = writeln!(out, "{}", answer.as_str()).and_then(|_| out.flush());
            i32::from(written.is_err())
        }
        _ => 1,
    }
}
