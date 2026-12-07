//! Built-in merge conflict editor.

use super::Ctx;
use crate::app::FalconApp;
use crate::git::conflict::{self, Choice, Segment};
use crate::tab::{CenterView, Done, MergeToolState, RepoTab, Selection};
use egui::{Color32, CornerRadius, RichText, Ui, Vec2};

pub fn open(tab: &mut RepoTab, cx: &mut Ctx, path: String) {
    tab.view = CenterView::Merge(Box::new(MergeToolState {
        path: path.clone(),
        segments: vec![],
        choices: vec![],
        output: String::new(),
        output_edited: false,
        origins: vec![],
        origins_key: 0,
        notice: None,
        ours_label: tab.head_branch().unwrap_or("HEAD").to_string(),
        theirs_label: "incoming".into(),
        binary: false,
        loaded: false,
        error: None,
    }));
    let repo_path = tab.path.clone();
    let tab_id = tab.id;
    cx.jobs.spawn(tab_id, move |_| {
        let res = (|| -> anyhow::Result<(Vec<Segment>, bool)> {
            let repo = git2::Repository::open(&repo_path)?;
            let wd = repo.workdir().ok_or_else(|| anyhow::anyhow!("bare repository"))?;
            let sides = crate::git::ops::conflict_sides(&repo, &path)?;
            if sides.binary {
                return Ok((vec![], true));
            }
            let text = std::fs::read_to_string(wd.join(&path)).unwrap_or_default();
            if conflict::has_markers(&text) {
                Ok((conflict::parse(&text), false))
            } else {
                Ok((
                    conflict::from_sides(sides.base.as_deref().unwrap_or(""), sides.ours.as_deref().unwrap_or(""), sides.theirs.as_deref().unwrap_or("")),
                    false,
                ))
            }
        })();
        Box::new(move |app: &mut FalconApp| {
            if let Some(t) = app.tab_mut(tab_id) {
                if let CenterView::Merge(m) = &mut t.view {
                    m.loaded = true;
                    match res {
                        Ok((segs, binary)) => {
                            let n = segs.iter().filter(|s| matches!(s, Segment::Conflict { .. })).count();
                            if let Some(Segment::Conflict { ours_label, theirs_label, .. }) = segs.iter().find(|s| matches!(s, Segment::Conflict { .. })) {
                                if !ours_label.is_empty() {
                                    m.ours_label = ours_label.clone();
                                }
                                if !theirs_label.is_empty() {
                                    m.theirs_label = theirs_label.clone();
                                }
                            }
                            m.choices = vec![Choice::Unresolved; n];
                            m.output = conflict::render(&segs, &m.choices);
                            m.segments = segs;
                            m.binary = binary;
                        }
                        Err(e) => m.error = Some(e.to_string()),
                    }
                }
            }
        })
    });
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let mut close = false;
    let mut save: Option<Option<String>> = None;
    let mut take_side: Option<bool> = None;
    // choice changes requested this frame: (conflict index, new choice)
    let mut changes: Vec<(usize, Choice)> = Vec::new();
    let CenterView::Merge(m) = &mut tab.view else { return };
    let n_conflicts = m.choices.len();
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Merge conflict").strong().color(pal.warn));
            ui.label(RichText::new(&m.path).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("\u{f05cd} Close").clicked() {
                    close = true;
                }
                let markers = conflict::has_markers(&m.output);
                let ok = m.loaded && !markers && !m.binary;
                if ui
                    .add_enabled(ok, egui::Button::new(RichText::new("Save & mark resolved").strong().color(Color32::WHITE)).fill(pal.accent))
                    .on_disabled_hover_text("Conflict markers remain in the output: pick a side for every conflict or edit the output")
                    .clicked()
                {
                    save = Some(Some(m.output.clone()));
                }
                if ui.button("Take all B (theirs)").clicked() {
                    if m.binary {
                        take_side = Some(false);
                    } else {
                        changes.extend((0..n_conflicts).map(|i| (i, Choice::Theirs)));
                    }
                }
                if ui.button("Take all A (ours)").clicked() {
                    if m.binary {
                        take_side = Some(true);
                    } else {
                        changes.extend((0..n_conflicts).map(|i| (i, Choice::Ours)));
                    }
                }
                if ui.button("Resolve as deleted").clicked() {
                    save = Some(None);
                }
            });
        });
    });
    if let Some(e) = &m.error {
        ui.label(RichText::new(e).color(pal.error));
    } else if !m.loaded {
        ui.vertical_centered(|ui| ui.spinner());
    } else if m.binary {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.label("Binary file: choose a whole side with the buttons above."));
    } else {
        let lang = crate::syntax::lang_for(&m.path);
        egui::Panel::bottom(egui::Id::unique(("merge_out", tab.id)))
            .resizable(true)
            .default_size(ui.available_height() * 0.45)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(6)))
            .show(ui, |ui| output_panel(m, ui, &pal, lang));
        egui::ScrollArea::vertical().id_salt("merge_segments").auto_shrink([false, false]).show(ui, |ui| {
            let mut ci = 0;
            let half = (ui.available_width() - 20.0) / 2.0;
            for seg in &m.segments {
                match seg {
                    Segment::Common(lines) => {
                        let n = lines.len();
                        let show: Vec<&String> = if n > 6 { lines.iter().take(2).chain(lines.iter().skip(n - 2)).collect() } else { lines.iter().collect() };
                        for (i, l) in show.iter().enumerate() {
                            if n > 6 && i == 2 {
                                ui.label(RichText::new(format!("   … {} unchanged lines …", n - 4)).color(pal.text_weak).size(11.0));
                            }
                            ui.label(RichText::new(l.trim_end_matches(['\n', '\r'])).monospace().color(pal.text_weak));
                        }
                    }
                    Segment::Conflict { ours, theirs, .. } => {
                        let idx = ci;
                        ci += 1;
                        let cur = m.choices[idx];
                        let border = if cur == Choice::Unresolved { pal.warn } else { pal.success };
                        egui::Frame::new().stroke(egui::Stroke::new(1.0, border)).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("Conflict {}", idx + 1)).strong());
                                for (c, label) in [
                                    (Choice::Ours, "A"),
                                    (Choice::Theirs, "B"),
                                    (Choice::OursThenTheirs, "A + B"),
                                    (Choice::TheirsThenOurs, "B + A"),
                                    (Choice::Unresolved, "unresolved"),
                                ] {
                                    if ui.selectable_label(cur == c, label).clicked() && cur != c {
                                        changes.push((idx, c));
                                    }
                                }
                            });
                            ui.horizontal_top(|ui| {
                                for (label, lines, color, pick) in [
                                    (format!("A — {}", m.ours_label), ours, pal.del_bg, Choice::Ours),
                                    (format!("B — {}", m.theirs_label), theirs, pal.add_bg, Choice::Theirs),
                                ] {
                                    ui.vertical(|ui| {
                                        ui.set_width(half);
                                        let chosen = matches!((cur, pick), (Choice::Ours, Choice::Ours) | (Choice::Theirs, Choice::Theirs) | (Choice::OursThenTheirs, _) | (Choice::TheirsThenOurs, _));
                                        let r = ui
                                            .add(egui::Button::selectable(chosen, RichText::new(format!("{} {label}", if chosen { super::widgets::icon::CHECK } else { super::widgets::icon::PLUS })).size(11.5)))
                                            .on_hover_text("Click to add / remove this side in the output");
                                        if r.clicked() {
                                            let next = match (cur, pick) {
                                                (Choice::Ours, Choice::Theirs) => Choice::OursThenTheirs,
                                                (Choice::Theirs, Choice::Ours) => Choice::TheirsThenOurs,
                                                (Choice::OursThenTheirs | Choice::TheirsThenOurs, Choice::Ours) => Choice::Theirs,
                                                (Choice::OursThenTheirs | Choice::TheirsThenOurs, Choice::Theirs) => Choice::Ours,
                                                (Choice::Ours, Choice::Ours) | (Choice::Theirs, Choice::Theirs) => Choice::Unresolved,
                                                _ => pick,
                                            };
                                            changes.push((idx, next));
                                        }
                                        egui::Frame::new().fill(color).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                                            ui.set_min_width(half - 8.0);
                                            if lines.is_empty() {
                                                ui.label(RichText::new("(empty)").italics().color(pal.text_weak));
                                            }
                                            for l in lines.iter() {
                                                ui.label(RichText::new(l.trim_end_matches(['\n', '\r'])).monospace());
                                            }
                                        });
                                    });
                                }
                            });
                        });
                        ui.add_space(4.0);
                    }
                }
            }
            ui.add_space(10.0);
        });
    }
    // apply the choices to the output, keeping manual edits outside the changed conflicts
    if !changes.is_empty() {
        for (idx, new) in changes {
            if idx >= m.choices.len() || m.choices[idx] == new {
                continue;
            }
            if m.output_edited {
                match conflict::apply_choice(&m.output, &m.segments, &m.choices, idx, new) {
                    Some(o) => m.output = o,
                    None => {
                        m.choices[idx] = new;
                        m.output = conflict::render(&m.segments, &m.choices);
                        m.output_edited = false;
                        m.notice = Some(format!("Conflict {} was edited by hand and could not be located: the output was rebuilt from the choices.", idx + 1));
                        continue;
                    }
                }
                m.choices[idx] = new;
            } else {
                m.choices[idx] = new;
                m.output = conflict::render(&m.segments, &m.choices);
            }
        }
        ui.ctx().request_repaint();
    }

    let path = m.path.clone();
    if close {
        tab.view = CenterView::Graph;
        tab.selection = Selection::Wip;
    }
    let path_for_next = path.clone();
    if let Some(content) = save {
        tab.op(cx.jobs, "Resolve conflict", move |r, _| {
            crate::git::ops::resolve_conflict(r, &path, content.as_deref())?;
            Ok(Done { message: Some(format!("Resolved {path}")), select_wip: true, ..Default::default() })
        });
        tab.view = CenterView::Graph;
        // continue with the next conflicted file, if any
        tab.pending_merge_tool = Some((std::time::Instant::now(), Some(path_for_next.clone())));
    } else if let Some(ours) = take_side {
        tab.op(cx.jobs, "Resolve conflict", move |r, _| {
            crate::git::ops::resolve_take_side(r, &path, ours)?;
            Ok(Done { message: Some(format!("Resolved {path}")), select_wip: true, ..Default::default() })
        });
        tab.view = CenterView::Graph;
        // continue with the next conflicted file, if any
        tab.pending_merge_tool = Some((std::time::Instant::now(), Some(path_for_next.clone())));
    }
}

/// Editable result of the merge: every line is tinted with its origin (A, B, conflict
/// markers, typed by hand) and syntax-highlighted.
fn output_panel(m: &mut MergeToolState, ui: &mut Ui, pal: &crate::theme::Palette, lang: crate::syntax::Lang) {
    use crate::git::conflict::Origin;
    let unresolved = m.choices.iter().filter(|c| **c == Choice::Unresolved).count();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Output").strong());
        if unresolved > 0 {
            ui.label(RichText::new(format!("{unresolved} conflict(s) left")).color(pal.warn).size(11.5));
        } else {
            ui.label(RichText::new(format!("{} all conflicts resolved", super::widgets::icon::CHECK)).color(pal.success).size(11.5));
        }
        legend(ui, pal.del_bg, "A");
        legend(ui, pal.add_bg, "B");
        legend(ui, pal.accent.gamma_multiply(0.30), "edited");
        if m.output_edited {
            ui.label(RichText::new("· edited by hand — your edits are kept when you change a choice").color(pal.text_weak).size(11.0));
            if ui.small_button("Reset to choices").on_hover_text("Discard manual edits and rebuild the output from the choices").clicked() {
                m.output_edited = false;
                m.output = conflict::render(&m.segments, &m.choices);
                m.notice = None;
            }
        }
    });
    if let Some(n) = &m.notice {
        ui.label(RichText::new(n).color(pal.warn).size(11.0));
    }
    // origins of the current text (cached)
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        m.output.hash(&mut h);
        format!("{:?}", m.choices).hash(&mut h);
        h.finish()
    };
    if key != m.origins_key {
        m.origins = if m.output_edited { conflict::origins_of(&m.output, &m.segments, &m.choices) } else { conflict::render_with_origins(&m.segments, &m.choices).1 };
        m.origins_key = key;
    }
    let bg_of = |o: Option<&Origin>| match o {
        Some(Origin::Ours) => pal.del_bg,
        Some(Origin::Theirs) => pal.add_bg,
        Some(Origin::Marker) => pal.warn.gamma_multiply(0.28),
        Some(Origin::Edited) => pal.accent.gamma_multiply(0.22),
        Some(Origin::Base) => pal.hunk_bg,
        _ => Color32::TRANSPARENT,
    };
    let (dark, text_color, warn) = (pal.dark, pal.text, pal.warn);
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        let font = egui::FontId::monospace(12.5);
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        for line in buf.as_str().split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            let is_marker = body.starts_with("<<<<<<<") || body.starts_with("=======") || body.starts_with(">>>>>>>");
            if is_marker {
                job.append(body, 0.0, egui::TextFormat::simple(font.clone(), warn));
            } else {
                for (a, b, c) in crate::syntax::highlight(body, lang, dark) {
                    job.append(&body[a..b], 0.0, egui::TextFormat::simple(font.clone(), c));
                }
            }
            job.append(&line[body.len()..], 0.0, egui::TextFormat::simple(font.clone(), text_color));
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    egui::Frame::new().fill(pal.bg).stroke(egui::Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(4)).show(ui, |ui| {
        egui::ScrollArea::both().id_salt("merge_output").auto_shrink([false, false]).show(ui, |ui| {
            // full-width line backgrounds go below the text
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            let out = egui::TextEdit::multiline(&mut m.output)
                .code_editor()
                .frame(egui::Frame::new())
                .margin(egui::Margin::symmetric(8, 6))
                .desired_width(f32::INFINITY)
                .desired_rows(20)
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);
            if out.response.changed() {
                m.output_edited = true;
                m.notice = None;
            }
            let left = ui.max_rect().left();
            let right = ui.clip_rect().right().max(ui.max_rect().right()).max(out.galley_pos.x + out.galley.size().x + 8.0);
            let mut shapes = Vec::new();
            let mut line = 0usize;
            for row in &out.galley.rows {
                let r = row.rect().translate(out.galley_pos.to_vec2());
                let c = bg_of(m.origins.get(line));
                if c != Color32::TRANSPARENT {
                    shapes.push(egui::Shape::rect_filled(egui::Rect::from_min_max(egui::pos2(left, r.top()), egui::pos2(right, r.bottom())), CornerRadius::ZERO, c));
                }
                if row.ends_with_newline {
                    line += 1;
                }
            }
            ui.painter().set(bg_slot, egui::Shape::Vec(shapes));
        });
    });
}

fn legend(ui: &mut Ui, color: Color32, label: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), egui::Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(2), color);
    ui.painter().rect_stroke(r, CornerRadius::same(2), egui::Stroke::new(1.0, color.gamma_multiply(2.5)), egui::StrokeKind::Inside);
    ui.label(RichText::new(label).size(11.0));
}
