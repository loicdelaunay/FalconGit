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
    let CenterView::Merge(m) = &mut tab.view else { return };
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Merge conflict").strong().color(pal.warn));
            ui.label(RichText::new(&m.path).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("\u{e5cd} Close").clicked() {
                    close = true;
                }
                let unresolved = m.choices.iter().filter(|c| **c == Choice::Unresolved).count();
                let ok = m.loaded && (unresolved == 0 || m.output_edited) && !m.binary;
                if ui
                    .add_enabled(ok, egui::Button::new(RichText::new("Save & mark resolved").strong().color(Color32::WHITE)).fill(pal.accent))
                    .on_disabled_hover_text(format!("{unresolved} conflict(s) left"))
                    .clicked()
                {
                    save = Some(Some(m.output.clone()));
                }
                if ui.button("Take all B (theirs)").clicked() {
                    if m.binary {
                        take_side = Some(false);
                    } else {
                        m.choices.iter_mut().for_each(|c| *c = Choice::Theirs);
                        m.output_edited = false;
                    }
                }
                if ui.button("Take all A (ours)").clicked() {
                    if m.binary {
                        take_side = Some(true);
                    } else {
                        m.choices.iter_mut().for_each(|c| *c = Choice::Ours);
                        m.output_edited = false;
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
        let before = m.choices.clone();
        egui::Panel::bottom(egui::Id::unique(("merge_out", tab.id)))
            .resizable(true)
            .default_size(ui.available_height() * 0.45)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::same(6)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Output").strong());
                    if m.output_edited {
                        ui.label(RichText::new("(edited manually)").color(pal.warn).size(11.0));
                        if ui.small_button("Reset to choices").clicked() {
                            m.output_edited = false;
                            m.output = conflict::render(&m.segments, &m.choices);
                        }
                    }
                });
                egui::ScrollArea::both().id_salt("merge_output").auto_shrink([false, false]).show(ui, |ui| {
                    let r = ui.add(egui::TextEdit::multiline(&mut m.output).code_editor().desired_width(f32::INFINITY).desired_rows(20));
                    if r.changed() {
                        m.output_edited = true;
                    }
                });
            });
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
                        egui::Frame::new().stroke(egui::Stroke::new(1.0, pal.warn)).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("Conflict {}", idx + 1)).strong());
                                let c = &mut m.choices[idx];
                                ui.selectable_value(c, Choice::Ours, "A");
                                ui.selectable_value(c, Choice::Theirs, "B");
                                ui.selectable_value(c, Choice::OursThenTheirs, "A + B");
                                ui.selectable_value(c, Choice::TheirsThenOurs, "B + A");
                                ui.selectable_value(c, Choice::Unresolved, "unresolved");
                            });
                            ui.horizontal_top(|ui| {
                                for (label, lines, color, pick) in [
                                    (format!("A — {}", m.ours_label), ours, pal.del_bg, Choice::Ours),
                                    (format!("B — {}", m.theirs_label), theirs, pal.add_bg, Choice::Theirs),
                                ] {
                                    ui.vertical(|ui| {
                                        ui.set_width(half);
                                        let chosen = matches!((m.choices[idx], pick), (Choice::Ours, Choice::Ours) | (Choice::Theirs, Choice::Theirs) | (Choice::OursThenTheirs, _) | (Choice::TheirsThenOurs, _));
                                        let r = ui.add(egui::Button::selectable(chosen, RichText::new(label).size(11.5)));
                                        if r.clicked() {
                                            m.choices[idx] = match (m.choices[idx], pick) {
                                                (Choice::Ours, Choice::Theirs) => Choice::OursThenTheirs,
                                                (Choice::Theirs, Choice::Ours) => Choice::TheirsThenOurs,
                                                _ => pick,
                                            };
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
            let _ = Vec2::ZERO;
        });
        if before != m.choices && !m.output_edited {
            m.output = conflict::render(&m.segments, &m.choices);
        }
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
