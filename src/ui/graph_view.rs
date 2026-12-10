//! The commit graph (central view).

use super::widgets::{self, icon, paint_avatar, paint_pill};
use super::Ctx;
use crate::git::{RefKind, RefLabel};
use crate::tab::{RepoTab, Selection};
use crate::theme::{lane_color, Palette};
use egui::epaint::CubicBezierShape;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use git2::Oid;

pub const ROW_H: f32 = 30.0;
const LANE_W: f32 = 24.0;
/// stroke width of graph edges
const EDGE_W: f32 = 2.2;
const HEADER_H: f32 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Wip,
    Row(usize),
    Ref(usize),
    LoadMore,
}

#[derive(Clone, Copy)]
struct Cols {
    refs: (f32, f32),
    graph: (f32, f32),
    msg: (f32, f32),
    author: (f32, f32),
    date: (f32, f32),
    sha: (f32, f32),
}

fn columns(cx: &Ctx, left: f32, width: f32) -> Cols {
    let c = &cx.settings.columns;
    let mut x = left;
    let take = |x: &mut f32, w: f32, show: bool| {
        let r = (*x, *x + if show { w } else { 0.0 });
        *x = r.1;
        r
    };
    let refs = take(&mut x, c.refs_width, c.show_refs);
    let graph = take(&mut x, c.graph_width, c.show_graph);
    let right_w = (if c.show_author { c.author_width } else { 0.0 })
        + (if c.show_date { c.date_width } else { 0.0 })
        + (if c.show_sha { c.sha_width } else { 0.0 });
    let msg_w = (left + width - x - right_w).max(120.0);
    let msg = take(&mut x, msg_w, true);
    let author = take(&mut x, c.author_width, c.show_author);
    let date = take(&mut x, c.date_width, c.show_date);
    let sha = take(&mut x, c.sha_width, c.show_sha);
    Cols { refs, graph, msg, author, date, sha }
}

pub fn show(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    if tab.loading && tab.graph.commits.is_empty() {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.spinner();
            ui.label(RichText::new("Loading repository…").color(pal.text_weak));
        });
        return;
    }
    if tab.graph_ui.search_open {
        search_bar(tab, ui, cx);
    }
    let full = ui.available_rect_before_wrap();
    let cols = columns(cx, full.left(), full.width());
    header(ui, cx, full, cols);

    let wip = tab.info.as_ref().map(|i| !i.is_bare).unwrap_or(false) && (!tab.status.is_clean() || tab.info.as_ref().map(|i| i.unborn).unwrap_or(false));
    let w = wip as usize;
    let graph = tab.graph.clone();
    let n_rows = graph.rows.len() + w + graph.truncated as usize;
    let scroll_id = ui.scope_id().with("graph_scroll");
    let mut sa = egui::ScrollArea::vertical().id_salt("graph_scroll").auto_shrink([false, false]);
    if let Some(r) = tab.graph_ui.scroll_to_row.take() {
        let (top, h): (f32, f32) = ui.data(|d| d.get_temp(scroll_id)).unwrap_or((0.0, 600.0));
        let y = (r + w) as f32 * ROW_H;
        if y < top || y + ROW_H > top + h {
            sa = sa.vertical_scroll_offset((y - h / 2.0).max(0.0));
        }
    }

    // keyboard navigation
    if !ui.ctx().egui_wants_keyboard_input() && tab.dialog.is_none() && !cx.modal_open {
        let (up, down) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        if up || down {
            let cur: Option<usize> = match &tab.selection {
                Selection::Wip => None,
                Selection::Commit(o) => graph.index.get(o).copied(),
                _ => None,
            };
            let next: Option<Option<usize>> = match (cur, up, down) {
                (None, _, true) if !graph.rows.is_empty() => Some(Some(0)),
                (Some(0), true, _) if wip => Some(None),
                (Some(c), true, _) if c > 0 => Some(Some(c - 1)),
                (Some(c), _, true) if c + 1 < graph.rows.len() => Some(Some(c + 1)),
                _ => None,
            };
            match next {
                Some(Some(r)) => {
                    let oid = graph.commits[r].oid;
                    tab.select_commit(oid, cx.jobs);
                    tab.graph_ui.scroll_to_row = Some(r);
                }
                Some(None) => tab.selection = Selection::Wip,
                None => {}
            }
        }
    }

    let out = sa.show_viewport(ui, |ui, viewport| {
        ui.set_height(n_rows as f32 * ROW_H);
        let origin = ui.max_rect().min;
        ui.data_mut(|d| d.insert_temp(scroll_id, (viewport.min.y, viewport.height())));
        let first = (viewport.min.y / ROW_H).floor().max(0.0) as usize;
        let last = ((viewport.max.y / ROW_H).ceil() as usize).min(n_rows);
        let width = ui.max_rect().width();
        let vis = Rect::from_min_size(origin + Vec2::new(0.0, first as f32 * ROW_H), Vec2::new(width, (last - first) as f32 * ROW_H));
        let resp = ui.interact(vis, ui.scope_id().with("graph_rows"), Sense::click_and_drag());
        let painter = ui.painter().clone();
        let mut pills: Vec<Pill> = Vec::new();
        let mut overlay: Option<(usize, Rect)> = None;
        let yc = |view_row: usize| origin.y + view_row as f32 * ROW_H + ROW_H / 2.0;
        let lane_x = |lane: u16| cols.graph.0 + 18.0 + lane as f32 * LANE_W;

        // ------------------------------------------------ hit testing
        let pointer = ui.ctx().pointer_latest_pos().filter(|p| vis.contains(*p) && ui.clip_rect().contains(*p));
        let mut hovered: Option<Hit> = None;
        if let Some(p) = pointer {
            let vr = ((p.y - origin.y) / ROW_H).floor() as usize;
            if vr < n_rows {
                hovered = Some(if wip && vr == 0 {
                    Hit::Wip
                } else if vr - w < graph.rows.len() {
                    if p.x >= cols.refs.0 && p.x < cols.refs.1 && graph.refs.contains_key(&graph.commits[vr - w].oid) {
                        Hit::Ref(vr - w)
                    } else {
                        Hit::Row(vr - w)
                    }
                } else {
                    Hit::LoadMore
                });
            }
        }

        // ------------------------------------------------ row backgrounds
        let selected_row: Option<usize> = match &tab.selection {
            Selection::Commit(o) => graph.index.get(o).copied(),
            _ => None,
        };
        let compare_rows: Vec<usize> = match &tab.selection {
            Selection::Compare(a, b) => [a, b].iter().filter_map(|o| graph.index.get(o).copied()).collect(),
            _ => vec![],
        };
        let current_match = tab.graph_ui.matches.get(tab.graph_ui.match_idx).copied();
        // the checked-out commit keeps a light tint, to see where HEAD is at a glance
        let checked_out_row = tab.head_oid().and_then(|h| graph.index.get(&h).copied());
        for vr in first..last {
            let rect = Rect::from_min_size(Pos2::new(origin.x, origin.y + vr as f32 * ROW_H), Vec2::new(width, ROW_H));
            let r = if wip && vr == 0 { None } else { Some(vr - w) };
            let is_sel = match r {
                None => tab.selection == Selection::Wip,
                Some(r) => selected_row == Some(r) || compare_rows.contains(&r),
            };
            if let Some(r) = r {
                if r < graph.rows.len() && tab.graph_ui.matches.binary_search(&r).is_ok() {
                    let c = if current_match == Some(r) { pal.warn.gamma_multiply(0.35) } else { pal.warn.gamma_multiply(0.14) };
                    painter.rect_filled(rect, CornerRadius::ZERO, c);
                }
            }
            if r.is_some() && r == checked_out_row && !is_sel {
                let lane = r.and_then(|r| graph.rows.get(r)).map(|x| x.lane as usize).unwrap_or(0);
                painter.rect_filled(rect, CornerRadius::ZERO, lane_color(lane).gamma_multiply(0.12));
            }
            if is_sel {
                let lane = r.and_then(|r| graph.rows.get(r)).map(|x| x.lane as usize).unwrap_or(0);
                painter.rect_filled(rect, CornerRadius::ZERO, lane_color(lane).gamma_multiply(0.22));
                painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, ROW_H)), CornerRadius::ZERO, lane_color(lane));
            } else if matches!(hovered, Some(Hit::Row(x)) | Some(Hit::Ref(x)) if Some(x) == r) || (hovered == Some(Hit::Wip) && r.is_none()) {
                painter.rect_filled(rect, CornerRadius::ZERO, pal.hover);
            }
        }

        // ------------------------------------------------ edges
        let gclip = Rect::from_min_max(Pos2::new(cols.graph.0, vis.top() - ROW_H), Pos2::new(cols.graph.1, vis.bottom() + ROW_H));
        let gp = painter.with_clip_rect(gclip.intersect(ui.clip_rect()));
        if cx.settings.columns.show_graph && !graph.rows.is_empty() {
            let gfirst = first.saturating_sub(w).max(1);
            let glast = (last.saturating_sub(w) + 1).min(graph.rows.len());
            for r in gfirst..glast {
                let row = &graph.rows[r];
                let prev_lane = graph.rows[r - 1].lane;
                for e in graph.edges_of(r) {
                    let p0 = Pos2::new(lane_x(e.from), yc(r - 1 + w));
                    let p1 = Pos2::new(lane_x(e.to), yc(r + w));
                    let stroke = Stroke::new(EDGE_W, lane_color(e.color as usize));
                    if e.from == e.to {
                        gp.line_segment([p0, p1], stroke);
                    } else {
                        let converge = e.to == row.lane;
                        let spawn = e.from == prev_lane;
                        // GitKraken-like elbows: the horizontal part sits on the row of the
                        // node in the leftmost lane, the vertical part in the other lane.
                        let horizontal_first = match (spawn, converge) {
                            (true, false) => Some(true),
                            (false, true) => Some(false),
                            (true, true) => Some(p0.x < p1.x),
                            _ => None,
                        };
                        match horizontal_first {
                            Some(h) => {
                                gp.add(Shape::line(elbow(p0, p1, h, 12.0), stroke));
                            }
                            None => {
                                let my = (p0.y + p1.y) / 2.0;
                                let (c1, c2) = (Pos2::new(p0.x, my), Pos2::new(p1.x, my));
                                gp.add(Shape::CubicBezier(CubicBezierShape::from_points_stroke([p0, c1, c2, p1], false, Color32::TRANSPARENT, stroke)));
                            }
                        }
                    }
                }
            }
            // lanes continuing below a truncated graph
            if graph.truncated && last >= graph.rows.len() + w {
                let r = graph.rows.len() - 1;
                for l in 0..graph.rows[r].width {
                    let x = lane_x(l);
                    gp.line_segment([Pos2::new(x, yc(r + w)), Pos2::new(x, yc(r + w) + ROW_H)], Stroke::new(EDGE_W, lane_color(l as usize).gamma_multiply(0.4)));
                }
            }
        }

        // ------------------------------------------------ WIP row
        if wip && first == 0 {
            let head_row = tab.head_oid().and_then(|h| graph.index.get(&h).copied());
            let lane = head_row.map(|r| graph.rows[r].lane).unwrap_or(0);
            let x = lane_x(lane);
            let y = yc(0);
            if cx.settings.columns.show_graph {
                if let Some(hr) = head_row {
                    let y1 = yc(hr + w).min(vis.bottom() + ROW_H);
                    let shapes = Shape::dashed_line(&[Pos2::new(x, y + 11.0), Pos2::new(x, y1)], Stroke::new(EDGE_W, lane_color(lane as usize).gamma_multiply(0.8)), 4.0, 3.0);
                    gp.extend(shapes);
                }
                gp.circle_filled(Pos2::new(x, y), 11.0, pal.bg);
                let dash = Shape::dashed_line(&circle_points(Pos2::new(x, y), 11.0, 28), Stroke::new(2.0, lane_color(lane as usize)), 3.0, 2.5);
                gp.extend(dash);
            }
            let total = tab.status.total();
            let label = if tab.commit_summary.trim().is_empty() { "// WIP".to_string() } else { tab.commit_summary.clone() };
            let mrect = Rect::from_min_max(Pos2::new(cols.msg.0 + 6.0, y - ROW_H / 2.0), Pos2::new(cols.msg.1 - 6.0, y + ROW_H / 2.0));
            let mp = painter.with_clip_rect(mrect);
            let g = mp.layout_no_wrap(label, FontId::proportional(13.0), pal.text_weak);
            let gw = g.size().x;
            mp.galley(Pos2::new(mrect.left(), y - g.size().y / 2.0), g, pal.text_weak);
            let counts = format!(
                "  {} {}   {} {}   {} {}",
                icon::PENCIL,
                tab.status.unstaged.iter().filter(|f| f.kind == crate::git::ChangeKind::Modified).count()
                    + tab.status.staged.iter().filter(|f| f.kind == crate::git::ChangeKind::Modified).count(),
                icon::PLUS,
                tab.status.unstaged.iter().filter(|f| f.kind == crate::git::ChangeKind::Untracked).count()
                    + tab.status.staged.iter().filter(|f| f.kind == crate::git::ChangeKind::Added).count(),
                icon::MINUS,
                tab.status.unstaged.iter().chain(tab.status.staged.iter()).filter(|f| f.kind == crate::git::ChangeKind::Deleted).count(),
            );
            if total > 0 {
                mp.text(Pos2::new(mrect.left() + gw + 8.0, y), Align2::LEFT_CENTER, counts, FontId::proportional(11.5), pal.text_weak);
            }
        }

        // ------------------------------------------------ commit rows
        let gfirst = first.saturating_sub(w);
        let glast = last.saturating_sub(w).min(graph.rows.len());
        let head_oid = tab.head_oid();
        let date_style = cx.settings.date_style;
        let avatars = cx.settings.show_avatars;
        for r in gfirst..glast {
            let vr = r + w;
            if vr < first {
                continue;
            }
            let c = &graph.commits[r];
            let row = &graph.rows[r];
            let y = yc(vr);
            let x = lane_x(row.lane);
            let color = lane_color(row.lane as usize);
            let is_stash = graph.stash_oids.contains(&c.oid);
            // refs column
            if let Some(labels) = graph.refs.get(&c.oid) {
                if cx.settings.columns.show_refs {
                    let (mut p, hidden) = draw_refs(ui, &painter, cols, y, x, labels, color, cx.settings.columns.show_graph, &pal, r);
                    pills.append(&mut p);
                    // expand all labels of this commit when hovering its (truncated) label cell
                    if hidden && tab.graph_ui.drop_menu.is_none() {
                        let cell = Rect::from_min_max(Pos2::new(cols.refs.0, y - ROW_H / 2.0), Pos2::new(cols.refs.1, y + ROW_H / 2.0));
                        let prev: Option<(usize, Rect)> = ui.data(|d| d.get_temp::<Option<(usize, Rect)>>(ui.scope_id().with("ref_overlay"))).flatten();
                        let ptr = ui.ctx().pointer_latest_pos();
                        let keep = prev.map(|(pr, rect)| pr == r && ptr.map(|p| rect.contains(p)).unwrap_or(false)).unwrap_or(false);
                        if keep || ptr.map(|p| cell.contains(p)).unwrap_or(false) {
                            overlay = Some((r, cell));
                        }
                    }
                }
            }
            // node
            if cx.settings.columns.show_graph {
                let p = Pos2::new(x, y);
                let is_head = head_oid == Some(c.oid);
                let selected = selected_row == Some(r);
                let outer = if is_stash {
                    let rr = Rect::from_center_size(p, Vec2::splat(16.0));
                    gp.rect_filled(rr, CornerRadius::same(3), pal.bg);
                    gp.rect_stroke(rr, CornerRadius::same(3), Stroke::new(2.0, color), StrokeKind::Middle);
                    gp.text(p, Align2::CENTER_CENTER, icon::STASH, FontId::proportional(11.0), color);
                    9.0
                } else if c.parents.len() > 1 {
                    // merge commits: small hollow-centred dot (GitKraken style)
                    gp.circle_filled(p, 6.5, color);
                    gp.circle_filled(p, 2.5, pal.bg);
                    6.5
                } else if avatars {
                    // lane-coloured ring around the author's picture
                    gp.circle_filled(p, 12.5, color);
                    gp.circle_filled(p, 10.5, pal.bg);
                    paint_avatar(&gp, p, 10.0, &c.author, &c.email);
                    12.5
                } else {
                    gp.circle_filled(p, 7.0, color);
                    gp.circle_filled(p, 3.0, pal.bg.gamma_multiply(0.6));
                    7.0
                };
                if is_head || selected {
                    let ring = if is_head { pal.text } else { color.gamma_multiply(0.8) };
                    gp.circle_stroke(p, outer + 2.5, Stroke::new(if is_head { 2.0 } else { 1.5 }, ring));
                }
            }
            // message
            let mrect = Rect::from_min_max(Pos2::new(cols.msg.0 + 6.0, y - ROW_H / 2.0), Pos2::new(cols.msg.1 - 6.0, y + ROW_H / 2.0));
            let text_color = if is_stash { pal.text_weak } else { pal.text };
            let mp = painter.with_clip_rect(mrect.intersect(ui.clip_rect()));
            let g = mp.layout_no_wrap(c.summary.clone(), FontId::proportional(13.0), text_color);
            mp.galley(Pos2::new(mrect.left(), y - g.size().y / 2.0), g, text_color);
            if cx.settings.columns.show_author {
                let ar = Rect::from_min_max(Pos2::new(cols.author.0 + 6.0, y - 10.0), Pos2::new(cols.author.1 - 4.0, y + 10.0));
                painter.with_clip_rect(ar.intersect(ui.clip_rect())).text(ar.left_center(), Align2::LEFT_CENTER, &c.author, FontId::proportional(12.0), pal.text_weak);
            }
            if cx.settings.columns.show_date {
                let dr = Rect::from_min_max(Pos2::new(cols.date.0 + 6.0, y - 10.0), Pos2::new(cols.date.1 - 4.0, y + 10.0));
                painter.with_clip_rect(dr.intersect(ui.clip_rect())).text(dr.left_center(), Align2::LEFT_CENTER, widgets::format_time(c.time, date_style), FontId::proportional(12.0), pal.text_weak);
            }
            if cx.settings.columns.show_sha {
                let sr = Rect::from_min_max(Pos2::new(cols.sha.0 + 6.0, y - 10.0), Pos2::new(cols.sha.1 - 4.0, y + 10.0));
                painter.with_clip_rect(sr.intersect(ui.clip_rect())).text(sr.left_center(), Align2::LEFT_CENTER, &c.oid.to_string()[..7], FontId::monospace(11.5), pal.text_weak);
            }
        }

        if graph.truncated && last == n_rows {
            let y = yc(n_rows - 1);
            painter.text(Pos2::new(cols.msg.0 + 6.0, y), Align2::LEFT_CENTER, format!("\u{f0ad0} Load more commits (showing {})", graph.commits.len()), FontId::proportional(13.0), pal.accent);
        }
        // overlay listing every label of the hovered commit (GitKraken-like expansion)
        let mut overlay_rect = None;
        if let Some((r, cell)) = overlay {
            let labels = graph.refs.get(&graph.commits[r].oid).cloned().unwrap_or_default();
            let items = ref_items(&labels);
            let color = lane_color(graph.rows[r].lane as usize);
            let lp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, ui.scope_id().with("ref_overlay_layer")));
            let h = items.len() as f32 * 24.0 + 6.0;
            // as wide as the widest label: it may overflow the column (over the graph)
            // so that long branch names are shown in full
            let max_w = (ui.clip_rect().right() - cell.left() - 24.0).max(cell.width() - 14.0);
            let widest = items
                .iter()
                .map(|it| ui.fonts_mut(|f| f.layout_no_wrap(format!("{} {}", it.icons, it.name), FontId::proportional(12.0), Color32::WHITE).size().x) + 12.0)
                .fold(0.0f32, f32::max)
                .min(max_w);
            let bg = Rect::from_min_size(Pos2::new(cell.left() + 2.0, cell.top()), Vec2::new(widest + 10.0, h));
            lp.add(egui::Shape::rect_filled(bg.translate(Vec2::new(0.0, 2.0)).expand(2.0), CornerRadius::same(8), Color32::from_black_alpha(90)));
            lp.rect_filled(bg.expand(1.0), CornerRadius::same(7), pal.border);
            lp.rect_filled(bg, CornerRadius::same(7), pal.panel);
            for (i, it) in items.iter().enumerate() {
                let y = bg.top() + 15.0 + i as f32 * 24.0;
                let rect = paint_pill(&lp, ui, Pos2::new(bg.left() + 5.0, y), &it.name, &it.icons, color, widest, it.is_head);
                pills.push(Pill { rect, label: it.primary.clone(), row: r, overlay: true });
            }
            overlay_rect = Some((r, bg.union(cell)));
        }
        ui.data_mut(|d| d.insert_temp(ui.scope_id().with("ref_overlay"), overlay_rect));
        (resp, hovered, pills)
    });

    // ------------------------------------------------ interactions
    let (resp, hovered, pills) = out.inner;
    let modifiers = ui.input(|i| i.modifiers);
    drag_and_drop(tab, ui, cx, &resp, hovered, &graph, &pills);
    if resp.clicked() {
        match hovered {
            Some(Hit::Wip) => {
                tab.selection = Selection::Wip;
                if !tab.view.is_graph() {
                    tab.view = crate::tab::CenterView::Graph;
                }
            }
            Some(Hit::Row(r)) | Some(Hit::Ref(r)) => {
                let oid = graph.commits[r].oid;
                match (&tab.selection, modifiers.command || modifiers.shift) {
                    (Selection::Commit(a), true) if *a != oid => {
                        let (a, b) = order(&graph, *a, oid);
                        tab.select_compare(a, b, cx.jobs);
                    }
                    _ => tab.select_commit(oid, cx.jobs),
                }
            }
            Some(Hit::LoadMore) => {
                cx.settings.max_commits += 20_000;
                tab.refresh(cx.jobs, cx.settings, true);
            }
            None => {}
        }
    }
    if resp.double_clicked() {
        if let Some(Hit::Ref(r)) = hovered {
            if let Some(labels) = graph.refs.get(&graph.commits[r].oid) {
                if let Some(l) = labels.iter().find(|l| l.kind == RefKind::LocalBranch && !l.is_head) {
                    tab.checkout_branch(cx.jobs, l.name.clone(), cx.settings.auto_stash_on_checkout);
                } else if let Some(l) = labels.iter().find(|l| l.kind == RefKind::RemoteBranch) {
                    tab.checkout_remote(cx.jobs, l.name.clone(), None);
                }
            }
        }
    }
    let ctx_id = ui.scope_id().with("graph_ctx_target");
    let ctx_label_id = ui.scope_id().with("graph_ctx_label");
    if resp.secondary_clicked() {
        ui.data_mut(|d| d.insert_temp(ctx_id, hovered));
        // the exact label under the pointer (inline or in the expanded list)
        let ptr = ui.ctx().pointer_latest_pos();
        let pill = ptr.and_then(|p| {
            pills.iter().filter(|x| x.overlay).chain(pills.iter().filter(|x| !x.overlay)).find(|x| x.rect.expand(2.0).contains(p)).map(|x| (x.label.clone(), x.row))
        });
        ui.data_mut(|d| d.insert_temp(ctx_label_id, pill));
        if let Some(Hit::Row(r)) | Some(Hit::Ref(r)) = hovered {
            if !matches!(tab.selection, Selection::Compare(..)) {
                tab.select_commit(graph.commits[r].oid, cx.jobs);
            }
        }
    }
    let target: Option<Hit> = ui.data(|d| d.get_temp(ctx_id)).flatten();
    let target_label: Option<(RefLabel, usize)> = ui.data(|d| d.get_temp::<Option<(RefLabel, usize)>>(ctx_label_id)).flatten();
    resp.context_menu(|ui| match (target, target_label.clone()) {
        (_, Some((label, _row))) => one_ref_menu(tab, ui, cx, &label),
        (Some(Hit::Ref(r)), None) => {
            let oid = graph.commits[r].oid;
            let labels = graph.refs.get(&oid).cloned().unwrap_or_default();
            ref_menus(tab, ui, cx, &labels);
            ui.separator();
            ui.menu_button(format!("Commit {}", &oid.to_string()[..7]), |ui| super::menus::commit_menu(tab, ui, cx, oid));
        }
        (Some(Hit::Row(r)), None) => {
            let oid = graph.commits[r].oid;
            if let Selection::Compare(a, b) = tab.selection.clone() {
                if ui.button("Copy SHAs").clicked() {
                    ui.ctx().copy_text(format!("{a} {b}"));
                    ui.close();
                }
                ui.separator();
            }
            super::menus::commit_menu(tab, ui, cx, oid);
        }
        (Some(Hit::Wip), None) => {
            if ui.button("Stage all changes").clicked() {
                tab.stage_all(cx.jobs);
                ui.close();
            }
            if ui.button("Stash all changes").clicked() {
                tab.dialog = Some(super::dialogs::TabDialog::Stash { message: String::new(), keep_index: false, paths: vec![] });
                ui.close();
            }
            if ui.button(format!("{} Discard all changes", icon::TRASH)).clicked() {
                tab.dialog = Some(super::dialogs::TabDialog::Confirm {
                    title: "Discard all changes".into(),
                    text: "Discard ALL staged and unstaged changes? (can be undone with Ctrl+Z)".into(),
                    action: super::dialogs::ConfirmAction::DiscardAll,
                });
                ui.close();
            }
        }
        _ => {
            ui.close();
        }
    });
}

fn order(graph: &crate::git::Graph, a: Oid, b: Oid) -> (Oid, Oid) {
    // older first
    let ia = graph.index.get(&a).copied().unwrap_or(0);
    let ib = graph.index.get(&b).copied().unwrap_or(0);
    if ia > ib { (a, b) } else { (b, a) }
}

fn ref_menus(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, labels: &[RefLabel]) {
    if labels.len() == 1 {
        one_ref_menu(tab, ui, cx, &labels[0]);
        return;
    }
    for l in labels {
        let ic = ref_icon(l.kind);
        ui.menu_button(format!("{ic} {}", l.name), |ui| one_ref_menu(tab, ui, cx, l));
    }
}

fn one_ref_menu(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, l: &RefLabel) {
    match l.kind {
        RefKind::LocalBranch => super::menus::local_branch_menu(tab, ui, cx, &l.name),
        RefKind::RemoteBranch => super::menus::remote_branch_menu(tab, ui, cx, &l.name),
        RefKind::Tag => super::menus::tag_menu(tab, ui, cx, &l.name),
        RefKind::Stash => {
            if let Some(s) = tab.info.as_ref().and_then(|i| i.stashes.iter().find(|s| format!("stash@{{{}}}", s.index) == l.name).cloned()) {
                super::menus::stash_menu(tab, ui, cx, s.index, &s.message);
            }
        }
        RefKind::Head => {
            ui.label("Detached HEAD");
        }
    }
}

fn ref_icon(k: RefKind) -> &'static str {
    match k {
        RefKind::LocalBranch => icon::COMPUTER,
        RefKind::RemoteBranch => icon::CLOUD,
        RefKind::Tag => icon::TAG,
        RefKind::Stash => icon::STASH,
        RefKind::Head => "\u{f05c8}",
    }
}

/// A label drawn on screen (for drag & drop hit testing).
pub struct Pill {
    rect: Rect,
    label: RefLabel,
    row: usize,
    overlay: bool,
}

struct RefItem {
    icons: String,
    name: String,
    is_head: bool,
    primary: RefLabel,
}

/// Groups labels for display: a local branch and its remote counterpart share one pill.
fn ref_items(labels: &[RefLabel]) -> Vec<RefItem> {
    let mut items = Vec::new();
    let mut used_remote = vec![false; labels.len()];
    let mut sorted: Vec<&RefLabel> = labels.iter().collect();
    sorted.sort_by_key(|l| (!l.is_head, l.kind as u8));
    for l in &sorted {
        if matches!(l.kind, RefKind::LocalBranch | RefKind::Head) {
            let mut icons = ref_icon(l.kind).to_string();
            for (j, r) in labels.iter().enumerate() {
                if r.kind == RefKind::RemoteBranch && r.name.split_once('/').map(|x| x.1) == Some(l.name.as_str()) {
                    used_remote[j] = true;
                    icons = format!("{} {}", icon::COMPUTER, icon::CLOUD);
                }
            }
            items.push(RefItem { icons, name: l.name.clone(), is_head: l.is_head, primary: (*l).clone() });
        }
    }
    for (j, l) in labels.iter().enumerate() {
        if matches!(l.kind, RefKind::LocalBranch | RefKind::Head) || used_remote[j] {
            continue;
        }
        items.push(RefItem { icons: ref_icon(l.kind).to_string(), name: l.name.clone(), is_head: false, primary: l.clone() });
    }
    items
}

/// Draws the labels of a row side by side; returns their rects and whether some are hidden.
#[allow(clippy::too_many_arguments)]
/// Polyline from `a` to `b` made of a straight horizontal and vertical part joined
/// by a rounded corner of radius `r`.
fn elbow(a: Pos2, b: Pos2, horizontal_first: bool, r: f32) -> Vec<Pos2> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let r = r.min(dx.abs()).min(dy.abs());
    let (sx, sy) = (dx.signum(), dy.signum());
    // centre of the rounded corner
    let center = if horizontal_first { Pos2::new(b.x - sx * r, a.y + sy * r) } else { Pos2::new(a.x + sx * r, b.y - sy * r) };
    let mut pts = vec![a];
    const N: usize = 8;
    // sweep 90° from the first leg's end to the second leg's start
    let a0 = if horizontal_first { Vec2::new(0.0, -sy) } else { Vec2::new(-sx, 0.0) };
    let a1 = if horizontal_first { Vec2::new(sx, 0.0) } else { Vec2::new(0.0, sy) };
    for i in 0..=N {
        let t = i as f32 / N as f32 * std::f32::consts::FRAC_PI_2;
        let v = a0 * t.cos() + a1 * t.sin();
        pts.push(center + v * r);
    }
    pts.push(b);
    pts
}

fn draw_refs(ui: &Ui, painter: &egui::Painter, cols: Cols, y: f32, node_x: f32, labels: &[RefLabel], color: Color32, connect: bool, _pal: &Palette, row: usize) -> (Vec<Pill>, bool) {
    let items = ref_items(labels);
    let mut out = Vec::new();
    if items.is_empty() {
        return (out, false);
    }
    let left = cols.refs.0 + 6.0;
    let right = cols.refs.1 - 6.0;
    let clip = Rect::from_min_max(Pos2::new(cols.refs.0, y - ROW_H / 2.0), Pos2::new(cols.refs.1, y + ROW_H / 2.0));
    let p = painter.with_clip_rect(clip.intersect(ui.clip_rect()));
    // GitKraken style: the main label only, followed by "+N" for the others
    let hidden = items.len() - 1;
    let reserve = if hidden > 0 { 30.0 } else { 0.0 };
    let it = &items[0];
    let avail = (right - left - reserve).max(40.0);
    let rect = paint_pill(&p, ui, Pos2::new(left, y), &it.name, &it.icons, color, avail, it.is_head);
    let truncated = rect.width() >= avail - 0.5;
    out.push(Pill { rect, label: it.primary.clone(), row, overlay: false });
    let mut end = rect.right();
    if hidden > 0 {
        let r2 = Rect::from_min_size(Pos2::new(rect.right() + 4.0, y - 9.0), Vec2::new(26.0, 18.0));
        p.rect_filled(r2, CornerRadius::same(9), color.gamma_multiply(0.55));
        p.text(r2.center(), Align2::CENTER_CENTER, format!("+{hidden}"), FontId::proportional(11.0), Color32::WHITE);
        end = r2.right();
    }
    if connect {
        painter.line_segment([Pos2::new(end, y), Pos2::new(node_x, y)], Stroke::new(1.5, color.gamma_multiply(0.7)));
    }
    (out, hidden > 0 || truncated)
}

fn circle_points(c: Pos2, r: f32, n: usize) -> Vec<Pos2> {
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            Pos2::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

fn header(ui: &mut Ui, cx: &mut Ctx, full: Rect, cols: Cols) {
    let pal = cx.pal;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full.width(), HEADER_H), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.panel_alt);
    let font = FontId::proportional(11.0);
    let title = |range: (f32, f32), t: &str| {
        if range.1 - range.0 > 10.0 {
            let r = Rect::from_min_max(Pos2::new(range.0 + 6.0, rect.top()), Pos2::new(range.1, rect.bottom()));
            ui.painter().with_clip_rect(r).text(r.left_center(), Align2::LEFT_CENTER, t, font.clone(), pal.text_weak);
        }
    };
    title(cols.refs, "BRANCH / TAG");
    title(cols.graph, "GRAPH");
    title(cols.msg, "COMMIT MESSAGE");
    title(cols.author, "AUTHOR");
    title(cols.date, "DATE");
    title(cols.sha, "SHA");
    // resize handles
    let c = &mut cx.settings.columns;
    let handle = |x: f32, id: &str, w: &mut f32, invert: bool| {
        let hr = Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::new(8.0, HEADER_H));
        let resp = ui.interact(hr, ui.scope_id().with(id), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        ui.painter().line_segment([Pos2::new(x, rect.top() + 4.0), Pos2::new(x, rect.bottom() - 4.0)], Stroke::new(1.0, pal.border));
        if resp.dragged() {
            let d = resp.drag_delta().x;
            *w = (*w + if invert { -d } else { d }).clamp(30.0, 900.0);
        }
    };
    if c.show_refs {
        handle(cols.refs.1, "h_refs", &mut c.refs_width, false);
    }
    if c.show_graph {
        handle(cols.graph.1, "h_graph", &mut c.graph_width, false);
    }
    if c.show_author {
        handle(cols.author.0, "h_author", &mut c.author_width, true);
    }
    if c.show_date {
        handle(cols.date.0, "h_date", &mut c.date_width, true);
    }
    if c.show_sha {
        handle(cols.sha.0, "h_sha", &mut c.sha_width, true);
    }
    // column visibility menu
    let menu_rect = Rect::from_min_size(rect.right_top() - Vec2::new(22.0, 0.0), Vec2::new(22.0, HEADER_H));
    ui.scope_builder(egui::UiBuilder::new().max_rect(menu_rect), |ui| {
        ui.menu_button(RichText::new("\u{f0429}").size(11.0), |ui| {
            let c = &mut cx.settings.columns;
            ui.checkbox(&mut c.show_refs, "Branch / Tag");
            ui.checkbox(&mut c.show_graph, "Graph");
            ui.checkbox(&mut c.show_author, "Author");
            ui.checkbox(&mut c.show_date, "Date");
            ui.checkbox(&mut c.show_sha, "SHA");
            ui.separator();
            ui.checkbox(&mut cx.settings.show_avatars, "Show avatars in graph");
            ui.horizontal(|ui| {
                ui.label("Dates:");
                ui.radio_value(&mut cx.settings.date_style, crate::settings::DateStyle::Relative, "Relative");
                ui.radio_value(&mut cx.settings.date_style, crate::settings::DateStyle::Absolute, "Absolute");
            });
        });
    });
}

fn search_bar(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx) {
    let pal = cx.pal;
    egui::Frame::new().fill(pal.panel_alt).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(icon::SEARCH);
            let r = ui.add(egui::TextEdit::singleline(&mut tab.graph_ui.search).hint_text("Search commits: message, author, SHA").desired_width(320.0));
            if tab.graph_ui.search_focus {
                r.request_focus();
                tab.graph_ui.search_focus = false;
            }
            if r.changed() {
                tab.update_search();
                tab.graph_ui.match_idx = 0;
                if let Some(&m) = tab.graph_ui.matches.first() {
                    tab.graph_ui.scroll_to_row = Some(m);
                }
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let n = tab.graph_ui.matches.len();
            ui.label(RichText::new(if n == 0 { "no results".to_string() } else { format!("{} of {}", tab.graph_ui.match_idx + 1, n) }).color(pal.text_weak));
            let go = |tab: &mut RepoTab, delta: isize| {
                if n > 0 {
                    tab.graph_ui.match_idx = ((tab.graph_ui.match_idx as isize + delta).rem_euclid(n as isize)) as usize;
                    let row = tab.graph_ui.matches[tab.graph_ui.match_idx];
                    tab.graph_ui.scroll_to_row = Some(row);
                    let oid = tab.graph.commits[row].oid;
                    tab.select_commit(oid, cx.jobs);
                }
            };
            if ui.small_button("\u{f0316}").clicked() {
                go(tab, -1);
            }
            if ui.small_button("\u{f05cf}").clicked() || enter {
                go(tab, 1);
                if enter {
                    tab.graph_ui.search_focus = true;
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) || ui.small_button("\u{f05cd}").clicked() {
                tab.graph_ui.search_open = false;
                tab.graph_ui.search.clear();
                tab.graph_ui.matches.clear();
            }
        });
    });
}

fn best_label(labels: &[RefLabel]) -> Option<RefLabel> {
    labels
        .iter()
        .find(|l| l.kind == RefKind::LocalBranch && l.is_head)
        .or_else(|| labels.iter().find(|l| l.kind == RefKind::LocalBranch))
        .or_else(|| labels.iter().find(|l| l.kind == RefKind::RemoteBranch))
        .or_else(|| labels.iter().find(|l| l.kind == RefKind::Tag))
        .cloned()
}

/// GitKraken-style drag & drop of a branch label onto another one.
fn drag_and_drop(tab: &mut RepoTab, ui: &mut Ui, cx: &mut Ctx, resp: &egui::Response, hovered: Option<Hit>, graph: &crate::git::Graph, pills: &[Pill]) {
    let pal = cx.pal;
    let ptr = ui.ctx().pointer_latest_pos();
    // overlay pills first (they are drawn on top)
    let pill_at = |p: Pos2| pills.iter().filter(|x| x.overlay).chain(pills.iter().filter(|x| !x.overlay)).find(|x| x.rect.expand(2.0).contains(p));
    if resp.drag_started() {
        let start = ui.input(|i| i.pointer.press_origin()).or(ptr);
        if let Some(pill) = start.and_then(|p| pill_at(p)) {
            tab.graph_ui.drag_src = Some((pill.label.clone(), pill.row));
        } else if let Some(Hit::Ref(r)) = hovered {
            if let Some(l) = graph.refs.get(&graph.commits[r].oid).and_then(|ls| best_label(ls)) {
                tab.graph_ui.drag_src = Some((l, r));
            }
        }
    }
    if let Some((src, src_row)) = tab.graph_ui.drag_src.clone() {
        if let Some(p) = ui.ctx().pointer_interact_pos() {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag_pill")));
            paint_pill(&painter, ui, p + Vec2::new(12.0, 0.0), &src.name, ref_icon(src.kind), lane_color(graph.rows[src_row].lane as usize), 260.0, true);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if let Some(pill) = pill_at(p).filter(|x| x.label.full != src.full) {
                painter.rect_stroke(pill.rect.expand(2.0), CornerRadius::same(5), Stroke::new(2.0, pal.accent), egui::StrokeKind::Outside);
            }
        }
        if resp.drag_stopped() || ui.input(|i| i.pointer.any_released()) {
            tab.graph_ui.drag_src = None;
            let p = ptr.unwrap_or_default();
            let target: Option<(RefLabel, usize)> = match pill_at(p) {
                Some(pill) if pill.label.full != src.full => Some((pill.label.clone(), pill.row)),
                Some(_) => None,
                None => match hovered {
                    Some(Hit::Ref(t)) | Some(Hit::Row(t)) if t != src_row => graph.refs.get(&graph.commits[t].oid).and_then(|ls| best_label(ls)).map(|l| (l, t)),
                    _ => None,
                },
            };
            if let Some((dst, row)) = target {
                let oid = graph.commits[row].oid;
                tab.graph_ui.drop_menu = Some(crate::tab::DropMenu {
                    src,
                    src_oid: graph.commits[src_row].oid,
                    dst,
                    dst_all: graph.refs.get(&oid).cloned().unwrap_or_default(),
                    dst_oid: oid,
                    pos: p,
                });
            }
        }
    }
    let Some(menu) = tab.graph_ui.drop_menu.clone() else { return };
    let (src, dst, pos) = (menu.src.clone(), menu.dst.clone(), menu.pos);
    let head = tab.head_branch().map(|s| s.to_string());
    let mut close = false;
    let area = egui::Area::new(egui::Id::unique(("drop_menu", tab.id))).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(260.0);
            let src_oid = menu.src_oid;
            // a detached HEAD is shown with its commit
            let src_name = if src.kind == RefKind::Head { format!("HEAD ({})", &src_oid.to_string()[..7]) } else { src.name.clone() };
            ui.label(RichText::new(format!("{src_name} → {}", dst.name)).color(pal.text_weak).size(11.0));
            ui.separator();
            let src_rev = match src.kind {
                RefKind::Head => src_oid.to_string(),
                RefKind::RemoteBranch => format!("refs/remotes/{}", src.name),
                _ => src.full.clone(),
            };
            let dst_is_head = dst.kind == RefKind::LocalBranch && Some(&dst.name) == head.as_ref();
            let src_is_head = src.kind == RefKind::LocalBranch && Some(&src.name) == head.as_ref();
            let dst_rev = if dst.kind == RefKind::RemoteBranch { format!("refs/remotes/{}", dst.name) } else { dst.full.clone() };
            let ident = cx.settings.identity_for(&tab.path);
            // checks out `local` (from `remote` when given), then merges `src_rev` into it
            let merge_into = |tab: &mut RepoTab, local: String, remote: Option<String>| {
                let s = src_rev.clone();
                let ident = ident.clone();
                tab.op(cx.jobs, format!("Merge {src_name} into {local}"), move |r, _| {
                    match &remote {
                        Some(rb) => {
                            crate::git::ops::checkout_remote_branch(r, rb, Some(&local))?;
                        }
                        None => crate::git::ops::checkout_branch(r, &local, false)?,
                    }
                    let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
                    let out = crate::git::ops::merge(r, &s, false, false, id)?;
                    Ok(crate::tab::Done { message: Some(format!("{out:?}")), conflicts: out == crate::git::ops::MergeOutcome::Conflicts, ..Default::default() })
                });
            };
            // ---- in the direction of the drag first: the dragged branch goes into / onto the target
            if dst.kind == RefKind::LocalBranch {
                if dst_is_head {
                    if ui.button(RichText::new(format!("Merge {src_name} into {}", dst.name)).strong()).clicked() {
                        tab.merge(cx.jobs, cx.settings, src_rev.clone(), false, false);
                        close = true;
                    }
                } else if ui
                    .button(RichText::new(format!("Merge {src_name} into {}", dst.name)).strong())
                    .on_hover_text(format!("Checks out {}, then merges {src_name} into it", dst.name))
                    .clicked()
                {
                    merge_into(tab, dst.name.clone(), None);
                    close = true;
                }
            }
            // push the dragged branch / detached HEAD to the remote branches of the target
            if matches!(src.kind, RefKind::LocalBranch | RefKind::Head) {
                for rl in menu.dst_all.iter().filter(|l| l.kind == RefKind::RemoteBranch) {
                    if let Some((remote, rb)) = rl.name.split_once('/') {
                        let label = RichText::new(format!("{} Push {src_name} to {}", icon::PUSH, rl.name));
                        if ui.button(if dst.kind == RefKind::RemoteBranch { label.strong() } else { label }).clicked() {
                            if src.kind == RefKind::Head {
                                tab.push_to(cx.jobs, cx.settings, remote.to_string(), src_oid.to_string(), rb.to_string(), false, false);
                            } else {
                                let has_upstream = tab.info.as_ref().and_then(|i| i.local.iter().find(|b| b.name == src.name)).map(|b| b.upstream.is_some()).unwrap_or(false);
                                tab.push_to(cx.jobs, cx.settings, remote.to_string(), src.name.clone(), rb.to_string(), false, !has_upstream);
                            }
                            close = true;
                        }
                    }
                }
            }
            // dropped on a remote branch: merge into its local branch (created / updated from it)
            if dst.kind == RefKind::RemoteBranch {
                if let Some((_, local)) = dst.name.split_once('/') {
                    let same = src.kind == RefKind::LocalBranch && src.name == local;
                    if !same
                        && ui
                            .button(format!("Merge {src_name} into {local}"))
                            .on_hover_text(format!(
                                "Checks out the local branch {local} (created from {0}, or brought up to date with it), then merges {src_name} into it. Push {local} afterwards to update {0}.",
                                dst.name
                            ))
                            .clicked()
                    {
                        merge_into(tab, local.to_string(), Some(dst.name.clone()));
                        close = true;
                    }
                }
            }
            if src_is_head && ui.button(format!("Rebase {} onto {}", src.name, dst.name)).clicked() {
                tab.rebase(cx.jobs, cx.settings, dst.name.clone());
                close = true;
            }
            if dst.kind == RefKind::LocalBranch && src.full != dst.full && ui.button(format!("Fast-forward {} to {src_name}", dst.name)).clicked() {
                tab.fast_forward_branch(cx.jobs, dst.name.clone(), src_oid);
                close = true;
            }
            // ---- the other direction (target into the current branch)
            if src_is_head || dst_is_head {
                ui.separator();
            }
            if src_is_head && ui.button(format!("Merge {} into {}", dst.name, src.name)).clicked() {
                tab.merge(cx.jobs, cx.settings, dst_rev, false, false);
                close = true;
            }
            if dst_is_head && ui.button(format!("Rebase {} onto {}", dst.name, src.name)).clicked() {
                tab.rebase(cx.jobs, cx.settings, src.name.clone());
                close = true;
            }
            if src_is_head && menu.dst_oid != tab.head_oid().unwrap_or(menu.dst_oid) {
                if ui.button(format!("Interactive rebase {} onto {}", src.name, dst.name)).clicked() {
                    super::rebase_view::start(tab, cx, menu.dst_oid, dst.name.clone());
                    close = true;
                }
                ui.menu_button(format!("Reset {} to this commit", src.name), |ui| {
                    for (m, label) in [
                        (crate::git::ops::ResetMode::Soft, "Soft — keep all changes"),
                        (crate::git::ops::ResetMode::Mixed, "Mixed — keep working copy"),
                        (crate::git::ops::ResetMode::Hard, "Hard — discard all changes"),
                    ] {
                        if ui.button(label).clicked() {
                            if m == crate::git::ops::ResetMode::Hard && cx.settings.confirm_dangerous {
                                tab.dialog = Some(super::dialogs::TabDialog::Confirm {
                                    title: "Hard reset".into(),
                                    text: format!("Reset {} to {} and discard all uncommitted changes?", src.name, dst.name),
                                    action: super::dialogs::ConfirmAction::Reset(menu.dst_oid, m),
                                });
                            } else {
                                tab.reset(cx.jobs, menu.dst_oid, m);
                            }
                            close = true;
                        }
                    }
                });
            }
            let src_branch = match src.kind {
                RefKind::LocalBranch => Some(src.name.clone()),
                RefKind::RemoteBranch => src.name.split_once('/').map(|x| x.1.to_string()),
                _ => None,
            };
            let dst_branch = match dst.kind {
                RefKind::LocalBranch => Some(dst.name.clone()),
                RefKind::RemoteBranch => dst.name.split_once('/').map(|x| x.1.to_string()),
                _ => None,
            };
            if let (Some(sb), Some(db)) = (src_branch, dst_branch) {
                if ui.button(format!("{} Start a pull request from {sb} to {db}", icon::PR)).clicked() {
                    tab.dialog = super::integrations_ui::create_pr_dialog(tab, cx.settings, &sb, Some(&db));
                    close = true;
                }
            }
            ui.separator();
            if ui.button("Cancel").clicked() {
                close = true;
            }
        });
    });
    if close || (area.response.clicked_elsewhere() && ui.input(|i| i.pointer.any_pressed())) || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        tab.graph_ui.drop_menu = None;
    }
}
