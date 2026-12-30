#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod files;
mod results;

use engine::{Document, Encoding, Kind, MAX_INPUT, Options, Problem, Unit};
use pulse_ui::{self as pulse, Latest, Shell, eframe, egui::*};
use results::{Action, Selection};
use std::{
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const PAGES: [(&str, &str); 7] = [
    ("\u{e721}", Kind::Auto.name()),
    ("\u{e943}", Kind::Json.name()),
    ("\u{e80a}", Kind::Csv.name()),
    ("\u{e71b}", Kind::Url.name()),
    ("\u{e8ab}", Kind::Percent.name()),
    ("\u{e823}", Kind::Timestamp.name()),
    ("\u{e8a5}", Kind::Text.name()),
];
const EDITOR: &str = "source-editor";

fn take_output_copy(input: &mut InputState) -> bool {
    // egui-winit reports Ctrl+Shift+C as Copy rather than a C key on Windows.
    let mut requested = input.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::C);
    if input.modifiers.ctrl && input.modifiers.shift && !input.modifiers.alt {
        input.events.retain(|event| {
            if event == &Event::Copy {
                requested = true;
                false
            } else {
                true
            }
        });
    }
    requested
}

fn main() {
    pulse::run("Bench", |_, shell| Bench {
        shell,
        page: 0,
        input: String::new(),
        options: Options::default(),
        work: Work::default(),
        view: Selection::Preview,
        focus: true,
        confirm: None,
        io: None,
        error: None,
    });
}

fn worker<T: Send + 'static>(
    ctx: &Context,
    task: impl FnOnce() -> T + Send + 'static,
) -> Result<Arc<Latest<T>>, String> {
    let target = Latest::new(ctx);
    let sender = target.clone();
    thread::Builder::new()
        .name("Bench work".into())
        .spawn(move || sender.post(task()))
        .map_err(|e| format!("Cannot start worker: {e}"))?;
    Ok(target)
}

type Analysis = Result<Document, Problem>;

struct Pending {
    revision: u64,
    ready: Arc<Latest<Analysis>>,
}

#[derive(Default)]
struct Work {
    revision: u64,
    due: Option<Instant>,
    pending: Option<Pending>,
    result: Option<Analysis>,
}

impl Work {
    fn changed(&mut self, input: &str, delay: Duration) {
        self.revision += 1;
        self.result = None;
        self.due = (!input.is_empty()).then(|| Instant::now() + delay);
    }

    fn poll(&mut self) {
        if let Some(job) = &self.pending
            && let Some(result) = job.ready.take()
        {
            // Never show or export the previous input after a fast edit, clear or mode change.
            if job.revision == self.revision {
                self.result = Some(result);
            }
            self.pending = None;
        }
    }

    fn submit(&mut self, ctx: &Context, input: &str, options: Options) {
        let Some(due) = self.due else { return };
        if self.pending.is_some() {
            return;
        }
        let wait = due.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        self.due = None;
        let input = input.to_owned();
        match worker(ctx, move || engine::analyze(&input, options)) {
            Ok(ready) => {
                self.pending = Some(Pending {
                    revision: self.revision,
                    ready,
                })
            }
            Err(message) => {
                self.result = Some(Err(Problem {
                    kind: options.kind,
                    message,
                }));
                ctx.request_repaint();
            }
        }
    }
}

enum Replace {
    Open(PathBuf),
    Clear,
}

enum FileResult {
    Input(Result<String, String>),
    Export(Result<(), String>),
}

struct Bench {
    shell: Shell,
    page: usize,
    input: String,
    options: Options,
    work: Work,
    view: Selection,
    focus: bool,
    confirm: Option<Replace>,
    io: Option<Arc<Latest<FileResult>>>,
    error: Option<String>,
}

impl Bench {
    fn replace(&mut self, ctx: &Context, text: String) {
        self.input = text;
        self.error = None;
        self.view = Selection::Preview;
        self.focus = true;
        TextEdit::store_state(ctx, Id::new(EDITOR), Default::default());
        self.work.changed(&self.input, Duration::ZERO);
    }

    fn file_task(&mut self, ctx: &Context, task: impl FnOnce() -> FileResult + Send + 'static) {
        self.error = None;
        match worker(ctx, task) {
            Ok(slot) => self.io = Some(slot),
            Err(message) => self.error = Some(message),
        }
    }

    fn poll_file(&mut self, ctx: &Context) {
        let Some(result) = self.io.as_ref().and_then(|job| job.take()) else {
            return;
        };
        self.io = None;
        match result {
            FileResult::Input(Ok(text)) => self.replace(ctx, text),
            FileResult::Export(Ok(())) => self.shell.notice("Exported to a new file."),
            FileResult::Input(Err(e)) | FileResult::Export(Err(e)) => self.error = Some(e),
        }
    }

    fn open(&mut self, ctx: &Context, path: PathBuf) {
        if self.input.is_empty() {
            self.file_task(ctx, move || FileResult::Input(files::read(&path)));
        } else {
            self.confirm = Some(Replace::Open(path));
        }
    }

    fn confirmation(&mut self, ctx: &Context) {
        let Some(replace) = self.confirm.as_ref() else {
            return;
        };
        let t = self.shell.t;
        let (heading, label) = match replace {
            Replace::Open(_) => ("Replace current input?", "Open file"),
            Replace::Clear => ("Clear the workspace?", "Clear"),
        };
        let mut accept = false;
        if pulse::dialog(ctx, t, heading, |ui| {
            if let Replace::Open(path) = replace {
                ui.add(
                    Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate(),
                );
            }
            ui.label("This discards the current input, results and editor undo history. Nothing is saved automatically.");
            ui.horizontal(|ui| {
                accept = ui.button(label).clicked();
                pulse::primary(ui, t, "Cancel").clicked() || accept
            })
            .inner
        }) {
            let action = self.confirm.take();
            if accept {
                match action {
                    Some(Replace::Clear) => self.replace(ctx, String::new()),
                    Some(Replace::Open(path)) => {
                        self.file_task(ctx, move || FileResult::Input(files::read(&path)))
                    }
                    None => {}
                }
            }
        }
    }

    fn output_action(&mut self, ctx: &Context, frame: &eframe::Frame, action: Action) {
        match action {
            Action::Copy(text) => {
                if text.contains('\0') {
                    self.shell.notice(
                        "Windows clipboard text cannot contain NUL. Export the result instead.",
                    );
                } else {
                    ctx.copy_text(text);
                    self.shell.notice("Copied to the Windows clipboard.");
                }
            }
            Action::Export => {
                let Some(Ok(doc)) = &self.work.result else {
                    return;
                };
                let output = self.view.output(doc);
                let dialog = rfd::FileDialog::new()
                    .set_parent(frame)
                    .set_title("Export to a new file")
                    .add_filter("Output", &[output.ext])
                    .set_file_name(format!(
                        "Bench-{}.{}",
                        output.name.replace(' ', "-"),
                        output.ext
                    ));
                if let Some(mut path) = dialog.save_file() {
                    if path.extension().is_none() {
                        path.set_extension(output.ext);
                    }
                    let text = output.text.clone();
                    self.file_task(ctx, move || FileResult::Export(files::export(&path, &text)));
                }
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let ctx = ui.ctx().clone();
        let enabled = self.confirm.is_none() && self.io.is_none();
        let mut open = enabled && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O));
        let mut clear = false;
        let t = self.shell.t;
        pulse::header(ui, self.options.kind.name(), |ui| {
            if !enabled {
                ui.disable();
            }
            open |= pulse::primary(ui, t, "Open file…")
                .on_hover_text("Open a UTF-8 file  (Ctrl+O)")
                .clicked();
            clear = ui
                .add_enabled(!self.input.is_empty(), Button::new("Clear"))
                .clicked();
            ui.label(pulse::small(t, "Offline · No history"));
        });
        if !enabled {
            return;
        }
        if open {
            if let Some(path) = rfd::FileDialog::new()
                .set_parent(frame)
                .add_filter("UTF-8 text", &["txt", "json", "csv", "log"])
                .add_filter("All files", &["*"])
                .pick_file()
            {
                self.open(&ctx, path);
            }
        } else if clear {
            self.confirm = Some(Replace::Clear);
        } else {
            let dropped = pulse::dropped(&ctx);
            if dropped.len() > 1 {
                self.error = Some("Drop just one UTF-8 file at a time.".into());
            } else if let Some(path) = dropped.into_iter().next() {
                self.open(&ctx, path);
            }
        }
    }

    fn input_panel(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        ui.horizontal_wrapped(|ui| {
            ui.label(pulse::section("Input"));
            ui.label(pulse::small(
                t,
                format!("{} / 256 KiB", pulse::bytes(self.input.len() as u64)),
            ));
        });
        let before = self.options;
        match self.options.kind {
            Kind::Timestamp => {
                ComboBox::from_id_salt("time-unit")
                    .selected_text(self.options.unit.label())
                    .width(184.)
                    .show_ui(ui, |ui| {
                        for unit in Unit::ALL {
                            ui.selectable_value(&mut self.options.unit, unit, unit.label());
                        }
                    });
            }
            Kind::Percent => {
                ComboBox::from_id_salt("encoding")
                    .selected_text(self.options.encoding.label())
                    .show_ui(ui, |ui| {
                        for mode in Encoding::ALL {
                            ui.selectable_value(&mut self.options.encoding, mode, mode.label());
                        }
                    });
                ui.checkbox(&mut self.options.form_spaces, "Form style (+ means space)");
            }
            kind => {
                ui.label(pulse::small(
                    t,
                    match kind {
                        Kind::Auto => "Select a format in the sidebar to override the guess.",
                        Kind::Csv => {
                            "Commas separate fields. Double embedded quotes. No header assumed."
                        }
                        Kind::Json => "One JSON value. Duplicate object keys are rejected.",
                        Kind::Url => "One URL or query. No navigation or network lookup.",
                        _ => "Use Escape for JSON quoting, or Encode for one URL component.",
                    },
                ));
            }
        }
        if before != self.options {
            self.work.changed(&self.input, Duration::ZERO);
        }
        let space = ui.available_size();
        let input_before = ui.input(|i| i.events.iter().any(|event| {
            matches!(event, Event::Paste(s) | Event::Text(s) if self.input.len() + s.len() > MAX_INPUT)
        })).then(|| self.input.clone());
        let response = ScrollArea::vertical()
            .id_salt("editor-scroll")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.input)
                        .id(Id::new(EDITOR))
                        .font(TextStyle::Monospace)
                        .hint_text(
                            "Type, paste or drop a UTF-8 file.\nUse sample data, not secrets.",
                        )
                        .margin(Margin::same(10))
                        .min_size(vec2(ui.available_width(), (space.y - 1.).max(60.)))
                        .desired_width(f32::INFINITY),
                )
            })
            .inner;
        if self.focus && ui.is_enabled() {
            response.request_focus();
            self.focus = false;
        }
        if response.changed() {
            if self.input.len() > MAX_INPUT
                && let Some(old) = input_before
            {
                self.input = old;
                TextEdit::store_state(ui.ctx(), Id::new(EDITOR), Default::default());
                self.shell
                    .notice("Edit would exceed 256 KiB. The previous input was kept.");
            }
            self.work.changed(&self.input, Duration::from_millis(170));
        }
    }

    fn result_panel(&mut self, ui: &mut Ui) -> Option<Action> {
        let t = self.shell.t;
        match &self.work.result {
            Some(Ok(doc)) => return results::show(ui, t, doc, &mut self.view),
            Some(Err(error)) => {
                ui.colored_label(
                    t.danger,
                    pulse::section(format!("{} error", error.kind.name())),
                );
                ui.add(Label::new(&error.message).wrap());
                ui.label(pulse::small(
                    t,
                    "Fix the input or choose a different format in the sidebar.",
                ));
            }
            None if !self.input.is_empty() => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Analyzing locally…");
                });
            }
            None => {
                ui.label(pulse::section("Preview"));
                ui.label("Enter data for a structured preview. Switch to an output to review, copy or export it.");
                ui.separator();
                ui.label(pulse::small(t, "Auto-detect recognizes JSON, CSV, URLs, query strings, percent escapes and timestamps. Small or ambiguous numbers can be forced to seconds or milliseconds under Timestamp."));
                ui.label(pulse::small(t, "Nothing is uploaded. The Windows clipboard and exported files are outside Bench."));
            }
        }
        None
    }

    fn workspace(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let ctx = ui.ctx().clone();
        let t = self.shell.t;
        if self.io.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Working with the selected file…");
            });
            return;
        }
        if let Some(error) = self.error.as_ref() {
            let dismiss = ui
                .horizontal(|ui| {
                    let dismiss = ui.small_button("Dismiss").clicked();
                    ui.add(Label::new(RichText::new(error).color(t.danger)).wrap());
                    dismiss
                })
                .inner;
            if dismiss {
                self.error = None;
            }
        }
        if self.confirm.is_some() {
            ui.disable();
        }
        let copy_requested = ui.is_enabled() && ctx.input_mut(take_output_copy);
        if ui.is_enabled() {
            let rejected = ctx.input_mut(|i| {
                let count = i.events.len();
                i.events
                    .retain(|event| !matches!(event, Event::Paste(s) if s.len() > MAX_INPUT));
                i.events.len() != count
            });
            if rejected {
                self.shell
                    .notice("Paste rejected. Choose up to 256 KiB of UTF-8 text.");
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter)) {
                self.work.changed(&self.input, Duration::ZERO);
            }
        }
        let width = (ui.available_width() - ui.spacing().item_spacing.x).max(2.);
        let left = (width * 0.43).max(248.).min(width * 0.5);
        let height = ui.available_height().max(1.);
        let frame_style = pulse::card(t).inner_margin(Margin::same(12));
        let mut action = None;
        ui.horizontal_top(|ui| {
            for (input, w) in [(true, left), (false, width - left)] {
                ui.allocate_ui_with_layout(vec2(w, height), Layout::top_down(Align::Min), |ui| {
                    frame_style.show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        ui.spacing_mut().item_spacing.y = 7.;
                        if input {
                            self.input_panel(ui);
                        } else {
                            action = self.result_panel(ui);
                        }
                    });
                });
            }
        });
        if !ui.is_enabled() {
            return;
        }
        if let Some(Ok(doc)) = &self.work.result {
            if copy_requested {
                action = Some(Action::Copy(self.view.output(doc).text.clone()));
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S)) {
                action = Some(Action::Export);
            }
        }
        if let Some(action) = action {
            self.output_action(&ctx, frame, action);
        }
    }
}

impl eframe::App for Bench {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.poll_file(ctx);
        self.work.poll();
        self.shell.nav(
            ctx,
            &mut self.page,
            &PAGES,
            "Ctrl+O  Open\nCtrl+Shift+C  Copy output\nCtrl+S  Export",
        );
        if Kind::ALL[self.page] != self.options.kind {
            self.options = Options {
                kind: Kind::ALL[self.page],
                ..Default::default()
            };
            self.view = Selection::Preview;
            self.work.changed(&self.input, Duration::ZERO);
        }
        pulse::body(self.shell.t).show(ctx, |ui| {
            self.header(ui, frame);
            self.workspace(ui, frame);
        });
        self.confirmation(ctx);
        self.work.submit(ctx, &self.input, self.options);
        self.shell.finish(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_shortcut_does_not_copy_the_input_or_steal_normal_copy() {
        let mut input = InputState::default();
        input.modifiers = Modifiers::CTRL;
        input.events.push(Event::Copy);
        assert!(!take_output_copy(&mut input));
        assert_eq!(input.events, [Event::Copy]);
        input.modifiers |= Modifiers::SHIFT;
        assert!(take_output_copy(&mut input));
        assert!(input.events.is_empty());
    }

    #[test]
    fn a_slow_result_from_before_clear_cannot_be_copied_or_exported() {
        let mut work = Work::default();
        let ready = Latest::new(&Context::default());
        work.changed("[1,2]", Duration::ZERO);
        work.pending = Some(Pending {
            revision: work.revision,
            ready: ready.clone(),
        });
        work.changed("", Duration::ZERO);
        ready.post(engine::analyze("[1,2]", Options::default()));
        work.poll();
        assert!(work.result.is_none() && work.pending.is_none() && work.due.is_none());
    }
}
