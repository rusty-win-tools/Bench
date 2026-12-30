use crate::engine::{Document, Kind, Output, Table};
use pulse_ui::{self as pulse, Palette, egui::*};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Selection {
    #[default]
    Preview,
    Text(&'static str),
}

impl Selection {
    pub fn output(self, doc: &Document) -> &Output {
        doc.outputs
            .iter()
            .find(|item| self == Self::Text(item.name))
            .unwrap_or(&doc.outputs[0])
    }
}

pub enum Action {
    Copy(String),
    Export,
}

fn hint(kind: Kind, output: &str) -> &'static str {
    match (kind, output) {
        (_, "Escape") => "Quote the exact original input as one JSON string.",
        (_, "Unescape") => "Return the text inside this JSON string.",
        (Kind::Csv, "Format") => "Quote every field. Record separator: CRLF.",
        (Kind::Csv, "Compact") => "Quote only when required. Record separator: CRLF.",
        (Kind::Csv, "JSON rows") => "JSON arrays of strings. The first record is data.",
        (Kind::Url, "Format") => "Components as JSON. Ordered query pairs preserve duplicate keys.",
        (Kind::Url, "Compact") => "Normalized URL or form-style query, not a network request.",
        (Kind::Timestamp, "Format") => "UTC with a Z suffix and up to nanosecond precision.",
        (Kind::Timestamp, "Compact") => "UTC in basic ISO 8601 notation.",
        (Kind::Timestamp, _) => "Exact decimal Unix time, including subsecond precision.",
        (Kind::Text, "Format") => "Normalize line endings to LF without trimming.",
        (Kind::Text, "Compact") => "Trim and collapse whitespace to single spaces.",
        (_, "Encode") => "Percent-encode as one UTF-8 URL component.",
        (_, "Decode") => "Decode one layer of percent escapes as UTF-8.",
        (_, "Compact") => "Remove JSON whitespace outside strings.",
        _ => "Indent JSON without changing string or number tokens.",
    }
}

pub fn show(ui: &mut Ui, t: Palette, doc: &Document, selection: &mut Selection) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        pulse::badge(ui, t, doc.kind.name());
        ui.label(pulse::small(t, &doc.summary));
    });
    if *selection != Selection::Preview
        && !doc
            .outputs
            .iter()
            .any(|o| *selection == Selection::Text(o.name))
    {
        *selection = Selection::Preview;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().button_padding = vec2(6., 5.);
        ui.spacing_mut().item_spacing = vec2(3., 3.);
        ui.selectable_value(selection, Selection::Preview, "Preview");
        for item in &doc.outputs {
            ui.selectable_value(selection, Selection::Text(item.name), item.name)
                .on_hover_text(hint(doc.kind, item.name));
        }
    });
    let output = selection.output(doc);
    ui.horizontal_wrapped(|ui| {
        if pulse::primary(ui, t, "Copy")
            .on_hover_text("Copy the full output  (Ctrl+Shift+C)")
            .clicked()
        {
            action = Some(Action::Copy(output.text.clone()));
        }
        if ui
            .button("Export…")
            .on_hover_text("Export to a new file  (Ctrl+S)")
            .clicked()
        {
            action = Some(Action::Export);
        }
        ui.label(pulse::small(
            t,
            format!(
                "{} · {}",
                output.name,
                pulse::bytes(output.text.len() as u64)
            ),
        ));
    });
    if *selection == Selection::Preview {
        ui.label(pulse::small(
            t,
            format!(
                "Click a cell to copy it. Copy and Export use {}.",
                output.name
            ),
        ));
        if doc.table.limited {
            ui.colored_label(
                t.warning,
                format!(
                    "Preview limited to {} rows × {} columns. Outputs are complete.",
                    doc.table.rows.len(),
                    doc.table.headers.len()
                ),
            );
        }
        if let Some(value) = grid(ui, t, &doc.table) {
            action = Some(Action::Copy(value));
        }
    } else {
        ui.label(pulse::small(t, hint(doc.kind, output.name)));
        let preview = text_preview(&output.text);
        if preview.len() < output.text.len() {
            ui.colored_label(
                t.warning,
                "Showing a prefix. Copy and Export use the entire result.",
            );
        }
        ScrollArea::vertical()
            .auto_shrink([false; 2])
            .id_salt(("output", output.name))
            .show(ui, |ui| {
                if preview.is_empty() {
                    ui.label(pulse::small(t, "Empty string"));
                } else {
                    ui.add(
                        Label::new(RichText::new(preview).monospace())
                            .wrap()
                            .selectable(true),
                    );
                }
            });
    }
    action
}

fn text_preview(text: &str) -> &str {
    let prefix = &text[..text.floor_char_boundary(32 * 1024)];
    let end = prefix
        .match_indices('\n')
        .nth(499)
        .map_or(prefix.len(), |(index, _)| index);
    &prefix[..end]
}

fn cell_label(value: &str, limit: usize) -> String {
    if value.is_empty() {
        return "(empty)".into();
    }
    let end = value.floor_char_boundary(limit);
    let mut display = value[..end]
        .replace('\r', "\\r")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
        .replace('\0', "\\0");
    if end < value.len() {
        display.push('…');
    }
    display
}

fn grid(ui: &mut Ui, t: Palette, table: &Table) -> Option<String> {
    let mut copied = None;
    let mut widths: Vec<f32> = table
        .headers
        .iter()
        .enumerate()
        .map(|(column, title)| {
            let longest = table
                .rows
                .iter()
                .take(40)
                .map(|row| row[column].chars().take(44).count())
                .max()
                .unwrap_or_default();
            (longest.max(title.len()) as f32 * 8.5 + 24.).clamp(86., 390.)
        })
        .collect();
    let spacing = 3.;
    let rest = ui.available_width() - widths.iter().sum::<f32>() - widths.len() as f32 * spacing;
    if let Some(last) = widths.last_mut() {
        *last += rest.max(0.);
    }
    let height = 34.;
    ui.spacing_mut().item_spacing = vec2(spacing, spacing);
    ui.spacing_mut().interact_size.y = height;
    ScrollArea::both()
        .id_salt("structure")
        .auto_shrink([false; 2])
        .show_rows(ui, height, table.rows.len() + 1, |ui, range| {
            for index in range {
                let header = index == 0;
                let row = if header {
                    &table.headers
                } else {
                    &table.rows[index - 1]
                };
                ui.horizontal(|ui| {
                    for (value, width) in row.iter().zip(&widths) {
                        let sense = if header {
                            Sense::hover()
                        } else {
                            Sense::click()
                        };
                        let (rect, response) = ui.allocate_exact_size(vec2(*width, height), sense);
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let label = cell_label(value, 160);
                        let bg = if header {
                            t.surface
                        } else if response.hovered() || response.has_focus() {
                            t.hover
                        } else if index % 2 == 1 {
                            t.base
                        } else {
                            t.panel
                        };
                        ui.painter().rect_filled(rect, 4, bg);
                        let font = if header {
                            pulse::bold(13.)
                        } else {
                            FontId::monospace(14.)
                        };
                        let ink = if header {
                            t.accent
                        } else if value.is_empty() {
                            t.sub
                        } else {
                            t.ink
                        };
                        pulse::text(
                            ui,
                            rect.shrink2(vec2(8., 0.)),
                            &label,
                            font,
                            ink,
                            Align::Min,
                        );
                        if !header {
                            response.widget_info(|| {
                                WidgetInfo::labeled(WidgetType::Button, true, &label)
                            });
                            if response
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_ui(|ui| {
                                    ui.set_max_width(400.);
                                    ui.monospace(cell_label(value, 1024));
                                })
                                .clicked()
                            {
                                copied = Some(value.clone());
                            }
                        }
                    }
                });
            }
        });
    copied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Options, analyze};

    #[test]
    fn switching_to_an_output_uses_the_entire_text_even_when_the_preview_is_clipped() {
        let source = format!("\"{}λ\"", "a".repeat(32766));
        let doc = analyze(&source, Options::default()).unwrap();
        let output = Selection::Text("Compact").output(&doc);
        let preview = text_preview(&output.text);
        assert_eq!(preview.len(), 32767);
        assert_eq!(output.text, source);
        assert_eq!(Selection::Preview.output(&doc).name, "Format");
    }
}
