use crate::app::*;
use eframe::egui::{self, Align, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use qiff::{
    diff::EntryState,
    icons::{self, Icon},
    model::{self, View},
    theme::*,
};

impl QiffApp {
    /// One tree for all folders (folders fold), one state column per input. Only visible rows are built.
    pub(crate) fn folder_workspace(&mut self, ui: &mut egui::Ui) {
        let (mut toggle, mut select, mut open) = (None, None, false);
        {
            let workspace = &self.workspaces[self.active];
            let View::Folders { roots, entries } = &workspace.view else {
                return;
            };
            let count = roots.len();
            let searching = !workspace.query.is_empty();
            let names = model::display_names(roots);
            let visible = model::visible_entries(
                entries,
                &workspace.collapsed,
                workspace.changes_only,
                &workspace.query,
            );
            ui.horizontal_wrapped(|ui| {
                for (index, (root, name)) in roots.iter().zip(&names).enumerate() {
                    ui.label(
                        RichText::new(name)
                            .size(12.0)
                            .strong()
                            .color(ink(pane_color(index))),
                    )
                    .on_hover_text(root.display().to_string());
                }
                if workspace.scan_hidden > 0 {
                    ui.label(
                        RichText::new(format!("· {} folders hidden", workspace.scan_hidden))
                            .size(11.0)
                            .color(muted()),
                    )
                    .on_hover_text(format!(
                        "Folders named {} are not scanned. Change the list under Hidden folders.",
                        workspace.hidden_dirs.join(", ")
                    ));
                }
                if !workspace.scan_errors.is_empty() {
                    ui.label(
                        RichText::new(format!("· {} unreadable", workspace.scan_errors.len()))
                            .size(11.0)
                            .color(ink(AMBER)),
                    )
                    .on_hover_text(
                        workspace
                            .scan_errors
                            .iter()
                            .take(20)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                }
                if searching {
                    ui.label(
                        RichText::new(format!(
                            "· {} of {} items match",
                            visible.len(),
                            entries.len()
                        ))
                        .size(11.0)
                        .color(muted()),
                    );
                }
            });
            ui.add_space(4.0);
            let (col_w, status_w, row_h) = (92.0, 200.0, 24.0);
            let letters: Vec<String> = (0..count)
                .map(|i| char::from(b'A' + i as u8).to_string())
                .collect();
            egui::Frame::new()
                .fill(bg())
                .stroke(Stroke::new(1.0_f32, border()))
                .corner_radius(9.0)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let path_w =
                        (ui.available_width() - count as f32 * col_w - status_w).max(160.0);
                    let (head, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
                    let painter = ui.painter();
                    painter.text(
                        Pos2::new(head.left() + 8.0, head.center().y),
                        egui::Align2::LEFT_CENTER,
                        "PATH",
                        FontId::proportional(10.0),
                        muted(),
                    );
                    for (index, name) in names.iter().enumerate() {
                        // Keep the end of long paths: that's the part that tells them apart.
                        let fit = (col_w / 6.0) as usize;
                        let chars = name.chars().count();
                        let shown = if chars > fit {
                            format!(
                                "…{}",
                                name.chars().skip(chars + 1 - fit).collect::<String>()
                            )
                        } else {
                            name.clone()
                        };
                        painter.text(
                            Pos2::new(
                                head.left() + path_w + (index as f32 + 0.5) * col_w,
                                head.center().y,
                            ),
                            egui::Align2::CENTER_CENTER,
                            shown,
                            FontId::proportional(10.5),
                            ink(pane_color(index)),
                        );
                    }
                    painter.text(
                        Pos2::new(
                            head.left() + path_w + count as f32 * col_w + status_w / 2.0,
                            head.center().y,
                        ),
                        egui::Align2::CENTER_CENTER,
                        "STATUS",
                        FontId::proportional(10.0),
                        muted(),
                    );
                    ui.separator();
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical()
                        .id_salt(("folder-rows", workspace.id))
                        .auto_shrink([false, false])
                        .max_height(ui.available_height() - 5.0)
                        .show_rows(ui, row_h, visible.len(), |ui, range| {
                            for &index in &visible[range] {
                                let entry = &entries[index];
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), row_h),
                                    Sense::click(),
                                );
                                let painter = ui.painter();
                                let selected = workspace.selected_entry == Some(index);
                                if selected {
                                    painter.rect(
                                        rect,
                                        4.0,
                                        raised(),
                                        Stroke::new(1.0_f32, ACCENT),
                                        egui::StrokeKind::Inside,
                                    );
                                } else if response.hovered() {
                                    painter.rect_filled(rect, 4.0, surface());
                                }
                                let differing = entry.states.iter().any(|s| *s != EntryState::Same);
                                let missing = entry.states.contains(&EntryState::Added);
                                let depth = if searching {
                                    0
                                } else {
                                    entry.relative.matches('/').count()
                                };
                                let mut x = rect.left() + 6.0 + depth as f32 * 16.0;
                                let arrow = Rect::from_min_size(
                                    Pos2::new(x, rect.top()),
                                    Vec2::new(16.0, row_h),
                                );
                                if entry.directory && !searching {
                                    let (c, r) = (arrow.center(), 4.0);
                                    let points = if workspace.collapsed.contains(&entry.relative) {
                                        vec![
                                            c + Vec2::new(-r * 0.6, -r),
                                            c + Vec2::new(r * 0.8, 0.0),
                                            c + Vec2::new(-r * 0.6, r),
                                        ]
                                    } else {
                                        vec![
                                            c + Vec2::new(-r, -r * 0.6),
                                            c + Vec2::new(r, -r * 0.6),
                                            c + Vec2::new(0.0, r * 0.8),
                                        ]
                                    };
                                    painter.add(egui::Shape::convex_polygon(
                                        points,
                                        muted(),
                                        Stroke::NONE,
                                    ));
                                }
                                x += 18.0;
                                let color = if missing {
                                    ink(ACCENT)
                                } else if differing {
                                    ink(AMBER)
                                } else {
                                    text()
                                };
                                icons::paint(
                                    ui,
                                    if entry.directory {
                                        Icon::Folder
                                    } else {
                                        Icon::File
                                    },
                                    Rect::from_center_size(
                                        Pos2::new(x + 7.0, rect.center().y),
                                        Vec2::splat(14.0),
                                    ),
                                    color,
                                );
                                let name = if searching {
                                    entry.relative.as_str()
                                } else {
                                    entry.relative.rsplit('/').next().unwrap_or(&entry.relative)
                                };
                                let path_cell = Rect::from_x_y_ranges(
                                    x + 20.0..=rect.left() + path_w - 6.0,
                                    rect.y_range(),
                                );
                                ui.painter().with_clip_rect(path_cell).text(
                                    Pos2::new(path_cell.left(), rect.center().y),
                                    egui::Align2::LEFT_CENTER,
                                    name,
                                    FontId::proportional(12.0),
                                    color,
                                );
                                let painter = ui.painter();
                                for (pane, state) in entry.states.iter().enumerate() {
                                    let (label, color) = match state {
                                        EntryState::Same => ("Same", TEAL),
                                        EntryState::Modified => ("Changed", AMBER),
                                        EntryState::Added => ("Missing", faint()),
                                        EntryState::Conflict => ("Differs", CHANGE_FG),
                                        EntryState::TypeMismatch => ("Type differs", CHANGE_FG),
                                        EntryState::Unreadable => ("Unreadable", CHANGE_FG),
                                    };
                                    painter.text(
                                        Pos2::new(
                                            rect.left() + path_w + (pane as f32 + 0.5) * col_w,
                                            rect.center().y,
                                        ),
                                        egui::Align2::CENTER_CENTER,
                                        label,
                                        FontId::proportional(10.5),
                                        ink(color),
                                    );
                                }
                                let label = entry.summary(&letters);
                                let color = if !differing {
                                    TEAL
                                } else if missing {
                                    ACCENT
                                } else {
                                    AMBER
                                };
                                let painter = painter.with_clip_rect(Rect::from_x_y_ranges(
                                    rect.left() + path_w + count as f32 * col_w..=rect.right(),
                                    rect.y_range(),
                                ));
                                painter.text(
                                    Pos2::new(
                                        rect.left()
                                            + path_w
                                            + count as f32 * col_w
                                            + status_w / 2.0,
                                        rect.center().y,
                                    ),
                                    egui::Align2::CENTER_CENTER,
                                    label,
                                    FontId::proportional(10.5),
                                    ink(color),
                                );
                                let on_arrow = response
                                    .interact_pointer_pos()
                                    .is_some_and(|p| arrow.contains(p));
                                if response.clicked() {
                                    select = Some(index);
                                    if entry.directory && on_arrow {
                                        toggle = Some(entry.relative.clone());
                                    }
                                }
                                if response.double_clicked() && !on_arrow {
                                    if entry.directory {
                                        toggle = Some(entry.relative.clone());
                                    } else {
                                        open = true;
                                    }
                                }
                                response.on_hover_text_at_pointer(&entry.relative);
                            }
                        });
                });
            // Keyboard: Enter opens / folds, Left / Right fold the selected folder.
            if !ui.ctx().wants_keyboard_input() {
                if let Some(entry) = workspace.selected_entry.and_then(|i| entries.get(i)) {
                    let (enter, left, right) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::Enter),
                            i.key_pressed(egui::Key::ArrowLeft),
                            i.key_pressed(egui::Key::ArrowRight),
                        )
                    });
                    let folded = workspace.collapsed.contains(&entry.relative);
                    if entry.directory && ((enter) || (left && !folded) || (right && folded)) {
                        toggle = Some(entry.relative.clone());
                    }
                    if !entry.directory && enter {
                        open = true;
                    }
                }
            }
        }
        let workspace = self.workspace_mut();
        if let Some(index) = select {
            workspace.selected_entry = Some(index);
        }
        if let Some(path) = toggle {
            if !workspace.collapsed.remove(&path) {
                workspace.collapsed.insert(path);
            }
        }
        if open {
            self.open_selected_entry();
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Identical").size(10.0).color(ink(TEAL)));
            ui.label(RichText::new("Content differs").size(10.0).color(ink(AMBER)));
            ui.label(RichText::new("Missing").size(10.0).color(ink(ACCENT)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.label(RichText::new("Double-click a file to compare it, a folder to fold it · Ctrl+F finds files (* and ? wildcards)").size(10.0).color(muted())); });
        });
    }
}
