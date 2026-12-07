//! Minimal built-in file editor (GitKraken "Edit file").

use super::Ctx;
use crate::tab::{CenterView, EditorState, RepoTab};
use egui::{RichText, Ui};

pub fn open(tab: &mut RepoTab, cx: &mut Ctx, path: String) {
    let full = format!("{}/{}", tab.workdir(), path);
    match std::fs::read(&full) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => tab.view = CenterView::Editor(Box::new(EditorState { path, original: text.clone(), content: text, error: None })),
            Err(_) => cx.toasts.error("This file is not valid UTF-8 text and cannot be edited here"),
        },
        Err(e) => cx.toasts.error(format!("Cannot open {path}: {e}")),
    }
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    let workdir = tab.workdir();
    let CenterView::Editor(ed) = &mut tab.view else { return };
    let dirty = ed.content != ed.original;
    let mut close = false;
    let mut save = ui.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S)));
    egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("\u{f1097} {}", ed.path)).strong());
            if dirty {
                ui.label(RichText::new("● modified").color(pal.warn).size(11.5));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("\u{f05cd} Close").clicked() {
                    close = true;
                }
                if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                    ed.content = ed.original.clone();
                }
                if ui.add_enabled(dirty, egui::Button::new(RichText::new("Save (Ctrl+S)").strong())).clicked() {
                    save = true;
                }
            });
        });
    });
    if let Some(e) = &ed.error {
        ui.label(RichText::new(e).color(pal.error));
    }
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        ui.add(egui::TextEdit::multiline(&mut ed.content).code_editor().desired_width(f32::INFINITY).desired_rows(40).lock_focus(true));
    });
    if save && dirty {
        match std::fs::write(format!("{workdir}/{}", ed.path), &ed.content) {
            Ok(()) => {
                ed.original = ed.content.clone();
                ed.error = None;
                cx.toasts.success(format!("Saved {}", ed.path));
                tab.refresh_status(cx.jobs);
            }
            Err(e) => ed.error = Some(format!("Save failed: {e}")),
        }
    }
    if close {
        tab.view = CenterView::Graph;
    }
}
