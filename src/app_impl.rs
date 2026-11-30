use qiff::icons::{self, Icon};

#[derive(Clone, Copy)]
enum Chunk {
    Copy {
        change: usize,
        from: usize,
        to: usize,
    },
    Drop {
        change: usize,
        pane: usize,
    },
}

/// Editor galley cache per pane: (text it was laid out from, style key, galley).
type GalleyCache = std::sync::Arc<(String, u64, std::sync::Arc<egui::Galley>)>;

#[derive(Default)]
struct PaneOut {
    offset: f32,
    clicked: Option<Option<usize>>,
    focused: bool,
    edited: bool,
    chunk: Option<Chunk>,
}

fn state_tint(state: CellState) -> Color32 {
    match state {
        CellState::Modified => AMBER,
        CellState::Added => TEAL,
        CellState::Missing => faint(),
        CellState::Same => Color32::TRANSPARENT,
    }
}

/// One line of text with word-level highlights; `content` may include its trailing newline.
fn line_job(
    content: &str,
    spans: &[(usize, usize)],
    tint: Color32,
    font: &FontId,
    line_height: Option<f32>,
    valign: egui::Align,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat {
        font_id: font.clone(),
        color: text(),
        line_height,
        valign,
        ..Default::default()
    };
    let strong = egui::TextFormat {
        background: tint.gamma_multiply(0.38),
        ..plain.clone()
    };
    let mut offset = 0;
    for &(start, end) in spans {
        if start < offset
            || end > content.len()
            || !content.is_char_boundary(start)
            || !content.is_char_boundary(end)
        {
            continue;
        }
        job.append(&content[offset..start], 0.0, plain.clone());
        job.append(&content[start..end], 0.0, strong.clone());
        offset = end;
    }
    job.append(&content[offset..], 0.0, plain);
    job
}

/// Meld-style block actions at the first row of each visible change: copy left, delete here, copy right.
#[allow(clippy::too_many_arguments)]
fn chunk_actions(
    ui: &mut egui::Ui,
    origin: Pos2,
    view: Rect,
    tops: &[f32],
    line_h: f32,
    comparison: &qiff::diff::FileComparison,
    pane: usize,
    panes_total: usize,
    selected: Option<usize>,
) -> Option<Chunk> {
    let mut action = None;
    let size = Vec2::new(20.0, (line_h - 4.0).max(14.0));
    let first = comparison
        .changes
        .partition_point(|c| tops[c.row + 1] <= view.min.y);
    for (change, block) in comparison.changes.iter().enumerate().skip(first) {
        if tops[block.row] > view.max.y {
            break;
        }
        let end = tops[(block.row
            + comparison
                .rows
                .iter()
                .skip(block.row)
                .take_while(|r| r.change == Some(change))
                .count())
        .min(tops.len() - 1)];
        let hovered = ui.rect_contains_pointer(Rect::from_x_y_ranges(
            origin.x + view.min.x..=origin.x + view.max.x,
            origin.y + tops[block.row]..=origin.y + end,
        ));
        if !hovered && selected != Some(change) {
            continue;
        }
        let has_lines = block.ranges.get(pane).is_some_and(|r| r.0 != r.1);
        let mut x = origin.x + view.max.x - 4.0;
        let y = origin.y + tops[block.row] + 2.0;
        for (icon, tip, act) in [
            (
                Icon::Right,
                "Copy this block to the pane on the right",
                (pane + 1 < panes_total).then(|| Chunk::Copy {
                    change,
                    from: pane,
                    to: pane + 1,
                }),
            ),
            (
                Icon::Difference,
                "Delete this block from this pane",
                has_lines.then_some(Chunk::Drop { change, pane }),
            ),
            (
                Icon::Left,
                "Copy this block to the pane on the left",
                (pane > 0).then(|| Chunk::Copy {
                    change,
                    from: pane,
                    to: pane - 1,
                }),
            ),
        ] {
            let Some(act) = act else {
                continue;
            };
            x -= size.x + 3.0;
            let rect = Rect::from_min_size(Pos2::new(x, y), size);
            // The editor underneath would show a text cursor; these are buttons.
            let response = ui
                .interact(
                    rect,
                    ui.id().with(("chunk", change, x as i32)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::Default)
                .on_hover_text(tip);
            let strong = response.hovered() || selected == Some(change);
            ui.painter().rect(
                rect,
                4.0,
                if response.hovered() {
                    pane_color(pane).gamma_multiply(0.35)
                } else {
                    raised()
                },
                Stroke::new(
                    1.0_f32,
                    if strong {
                        pane_color(pane).gamma_multiply(0.8)
                    } else {
                        border()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            icons::paint(
                ui,
                icon,
                rect.shrink(3.0),
                if strong { text() } else { muted() },
            );
            if response.clicked() {
                action = Some(act);
            }
        }
    }
    action
}

impl QiffApp {
    fn rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("rail")
            .exact_width(74.0)
            .frame(egui::Frame::new().fill(rail()))
            .show(ctx, |ui| {
                ui.add_space(21.0);
                ui.vertical_centered(|ui| {
                    qiff::art::add(ui, qiff::art::LOGO, Vec2::splat(44.0));
                });
                ui.add_space(30.0);
                for (nav, glyph, label) in [
                    (Nav::Workspaces, Icon::Plus, "New comparison"),
                    (Nav::Compare, Icon::Compare, "Compare"),
                    (Nav::Saved, Icon::File, "Recent comparisons"),
                ] {
                    let selected = self.nav == nav;
                    let response = ui
                        .vertical_centered(|ui| {
                            let button = egui::Button::new("")
                                .fill(if selected {
                                    raised()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::new(48.0, 43.0));
                            let r = ui.add(button).on_hover_text(label);
                            icons::paint(
                                ui,
                                glyph,
                                Rect::from_center_size(r.rect.center(), Vec2::splat(22.0)),
                                if selected { ACCENT } else { muted() },
                            );
                            ui.add_space(5.0);
                            ui.label(
                                RichText::new(label.split(' ').next().unwrap())
                                    .size(10.0)
                                    .color(if selected { text() } else { muted() }),
                            );
                            r
                        })
                        .inner;
                    if response.clicked() {
                        self.nav = nav;
                    }
                    ui.add_space(15.0);
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.add_space(17.0);
                    if ui
                        .add(theme::icon("?"))
                        .on_hover_text("Keyboard shortcuts")
                        .clicked()
                    {
                        self.shortcuts = true;
                    }
                    ui.add_space(8.0);
                    if icons::button(ui, Icon::Settings, "Preferences").clicked() {
                        self.preferences = true;
                    }
                });
            });
    }

    fn top_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            ui.label(RichText::new("qiff").size(23.0).strong().color(text()));
            ui.label(RichText::new("/").size(18.0).color(border()));
            ui.label(
                RichText::new("Comparison workspace")
                    .size(13.0)
                    .color(muted()),
            );
            if self.nav != Nav::Workspaces {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(theme::primary("New comparison")).clicked() {
                        self.nav = Nav::Workspaces;
                    }
                });
            }
        });
    }

    fn new_workspace(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::symmetric(42, 25))).show(ctx, |ui| {
            self.top_header(ui);
            ui.add_space(20.0);
            egui::ScrollArea::vertical().id_salt("qiff-new").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(1060.0));
            ui.vertical(|ui| {
                egui::Frame::new().fill(surface()).stroke(Stroke::new(1.0_f32, border())).corner_radius(18.0).inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() * 0.49).max(320.0));
                            ui.add_space(12.0);
                            ui.label(RichText::new("See every side.").font(FontId::proportional(32.0)).strong().color(text()));
                            ui.add_space(10.0);
                            ui.label(RichText::new("Different files. One clear picture.").size(16.0).color(ink(ACCENT)));
                            ui.add_space(10.0);
                            ui.label(RichText::new("Compare up to four files or folders, find what changed, and move forward with confidence.").size(13.0).color(muted()));
                            ui.add_space(18.0);
                            theme::pill(ui, "LOCAL BY DESIGN", TEAL);
                        });
                        // Same light-purple card as the README: the white parrot and wordmark need it on the light theme.
                        egui::Frame::new().fill(ACCENT).corner_radius(16.0).inner_margin(egui::Margin::symmetric(28, 14)).show(ui, |ui| {
                            qiff::art::add(ui, qiff::art::MASCOT, Vec2::new(150.0, 200.0));
                        });
                    });
                });
                ui.add_space(22.0);
                ui.columns(2, |columns| {
                    for ((kind, icon, title, subtitle, color), ui) in [
                        (InputKind::Files, Icon::Compare, "Compare files", "Two, three or four versions, side by side.", ACCENT),
                        (InputKind::Folders, Icon::Folder, "Compare folders", "Find additions, edits and missing files.", TEAL),
                    ].into_iter().zip(columns.iter_mut()) {
                        let selected = self.draft.kind == kind;
                        let response = egui::Frame::new().fill(if selected { raised() } else { surface() }).stroke(Stroke::new(if selected { 1.5_f32 } else { 1.0_f32 }, if selected { color } else { border() })).corner_radius(12.0).inner_margin(18.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                icons::add(ui, icon, 28.0, color);
                                ui.label(RichText::new(title).size(17.0).strong().color(text()));
                                if selected { ui.with_layout(Layout::right_to_left(Align::Center), |ui| { icons::add(ui, Icon::Check, 18.0, color); }); }
                            });
                            ui.add_space(6.0);
                            ui.label(RichText::new(subtitle).size(12.5).color(muted()));
                        }).response.interact(Sense::click());
                        if response.clicked() { self.draft.kind = kind; self.draft.paths.clear(); }
                    }
                });
                ui.add_space(24.0);
                egui::Frame::new().fill(surface()).stroke(Stroke::new(1.0_f32, border())).corner_radius(12.0).inner_margin(24.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Your comparison").size(15.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.label(RichText::new("Up to 4 inputs").size(11.0).color(muted())); });
                    });
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary(match self.draft.kind { InputKind::Files => "Choose files…", InputKind::Folders => "Choose folders…" })).clicked() { self.pick_draft(); }
                        ui.label(RichText::new("Select them together, or start with a pair.").size(12.0).color(muted()));
                    });
                    ui.add_space(12.0);
                    if self.draft.paths.is_empty() {
                        ui.label(RichText::new("Nothing selected yet").size(12.0).color(faint()));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            for (index, path) in self.draft.paths.iter().enumerate() {
                                egui::Frame::new().fill(raised()).corner_radius(7.0).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                                    ui.label(RichText::new(format!("{}  {}", pane_letter(index), path.display())).size(12.0).color(text()));
                                });
                            }
                        });
                    }
                    ui.add_space(22.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(self.draft.paths.len() >= 2, theme::primary("Start comparing")).clicked() { let paths = self.draft.paths.clone(); self.open_paths(paths); self.draft.paths.clear(); }
                        if ui.add(theme::button("Open four-way example")).clicked() {
                            self.workspaces.push(Workspace::demo(self.next_id)); self.next_id += 1; self.active = self.workspaces.len() - 1; self.nav = Nav::Compare;
                        }
                    });
                });
            });
            ui.add_space(20.0);
            ui.label(RichText::new("Your files stay on your computer. No uploads, no accounts.").size(11.0).color(muted()));
            });
        });
    }

    fn compare_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(bg())
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                self.header_row(ui);
                self.comparison_toolbar(ui);
                ui.add_space(4.0);
                match self.workspace().kind() {
                    InputKind::Files => self.file_workspace(ui),
                    InputKind::Folders => self.folder_workspace(ui),
                }
            });
    }

    /// Tabs on the left, document actions on the right: one compact row.
    fn header_row(&mut self, ui: &mut egui::Ui) {
        let files = self.workspace().kind() == InputKind::Files;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (mut select, mut close) = (None, None);
            for (index, workspace) in self.workspaces.iter().enumerate() {
                let selected = index == self.active;
                let tab = egui::Frame::new()
                    .fill(if selected {
                        raised()
                    } else {
                        Color32::TRANSPARENT
                    })
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::add(
                                ui,
                                if workspace.kind() == InputKind::Files {
                                    Icon::Compare
                                } else {
                                    Icon::Folder
                                },
                                15.0,
                                if selected { ACCENT } else { muted() },
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&workspace.title)
                                        .size(12.0)
                                        .color(if selected { text() } else { muted() }),
                                )
                                .selectable(false)
                                .truncate(),
                            );
                            if workspace.unsaved() > 0 {
                                ui.label(RichText::new("●").size(10.0).color(ink(AMBER)))
                                    .on_hover_text("Unsaved changes");
                            }
                            let (x, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            x
                        })
                        .inner
                    });
                let close_rect = tab.inner;
                let response = tab.response.interact(Sense::click());
                // The tab's own click sense sits on top, so hit-test the × by pointer position.
                let over_close = ui.rect_contains_pointer(close_rect);
                if over_close {
                    ui.painter().rect_filled(close_rect, 4.0, border());
                }
                icons::paint(
                    ui,
                    Icon::Difference,
                    close_rect.shrink(3.0),
                    if over_close { text() } else { muted() },
                );
                let response = if over_close {
                    response.on_hover_text("Close - Ctrl+W")
                } else {
                    response
                };
                if response.clicked() {
                    if over_close {
                        close = Some(index);
                    } else {
                        select = Some(index);
                    }
                }
                if response.middle_clicked() {
                    close = Some(index);
                }
            }
            if let Some(index) = select {
                self.active = index;
            }
            if let Some(index) = close {
                self.close_workspace(index, false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ctx = ui.ctx().clone();
                if icons::button(ui, Icon::Plus, "New comparison - Ctrl+N").clicked() {
                    self.nav = Nav::Workspaces;
                }
                if icons::button(ui, Icon::Reload, "Reload from disk - F5").clicked() {
                    self.action(Action::Reload, &ctx);
                }
                if files {
                    let can_undo = !self.workspace().undo.is_empty();
                    let can_redo = !self.workspace().redo.is_empty();
                    if ui
                        .add_enabled(can_redo, theme::button("Redo"))
                        .on_hover_text("Redo - Ctrl+Shift+Z or Ctrl+Y")
                        .clicked()
                    {
                        self.action(Action::Redo, &ctx);
                    }
                    if ui
                        .add_enabled(can_undo, theme::button("Undo"))
                        .on_hover_text("Undo the last block copy, delete or typing - Ctrl+Z")
                        .clicked()
                    {
                        self.action(Action::Undo, &ctx);
                    }
                    if ui
                        .add(theme::button("Save all"))
                        .on_hover_text("Save every modified pane - Ctrl+Shift+S saves as")
                        .clicked()
                    {
                        self.action(Action::SaveAll, &ctx);
                    }
                    if ui
                        .add(theme::primary("Save"))
                        .on_hover_text("Save focused pane - Ctrl+S")
                        .clicked()
                    {
                        self.action(Action::Save, &ctx);
                    }
                }
            });
        });
    }

    fn comparison_toolbar(&mut self, ui: &mut egui::Ui) {
        let (selected, total, kind, busy, inputs) = {
            let w = self.workspace();
            (
                w.selected_change.map(|i| i + 1).unwrap_or(0),
                w.change_count(),
                w.kind(),
                w.busy,
                w.pane_count(),
            )
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let ctx = ui.ctx().clone();
            if icons::button(ui, Icon::Up, "Previous change - Alt+Up").clicked() {
                self.action(Action::Previous, &ctx);
            }
            if icons::button(ui, Icon::Down, "Next change - Alt+Down").clicked() {
                self.action(Action::Next, &ctx);
            }
            let status = if busy {
                "Comparing…".to_owned()
            } else if total == 0 {
                "No differences".to_owned()
            } else if kind == InputKind::Files {
                format!("Change {} of {}", selected.max(1), total)
            } else {
                format!("{total} differing files")
            };
            ui.label(RichText::new(status).size(12.0).color(ink(if total > 0 {
                AMBER
            } else {
                TEAL
            })));
            let items = match &self.workspace().view {
                View::Folders { entries, .. } => format!(" · {} items", entries.len()),
                _ => String::new(),
            };
            ui.label(
                RichText::new(format!("· {inputs} inputs{items}"))
                    .size(11.0)
                    .color(muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(theme::button("Find"))
                    .on_hover_text("Find - Ctrl+F")
                    .clicked()
                {
                    self.find_open = !self.find_open;
                }
                if kind == InputKind::Files {
                    let mut map = self.workspace().show_map;
                    if theme::toggle(ui, &mut map, "Overview")
                        .on_hover_text("Change overview beside the panes - F9")
                        .changed()
                    {
                        self.workspace_mut().show_map = map;
                    }
                    let mut ignore = self.workspace().ignore_blank;
                    if theme::toggle(ui, &mut ignore, "Ignore blank lines").changed() {
                        self.workspace_mut().ignore_blank = ignore;
                        self.schedule();
                    }
                    let mut wrap = self.wrap;
                    if theme::toggle(ui, &mut wrap, "Wrap lines")
                        .on_hover_text("Wrapped view is read-only")
                        .changed()
                    {
                        self.wrap = wrap;
                    }
                } else {
                    let mut changes_only = self.workspace().changes_only;
                    if theme::toggle(ui, &mut changes_only, "Changes only")
                        .on_hover_text("Hide identical files and folders")
                        .changed()
                    {
                        self.workspace_mut().changes_only = changes_only;
                    }
                    ui.add_space(6.0);
                    let workspace = self.workspace_mut();
                    if ui
                        .add(theme::button("Collapse all"))
                        .on_hover_text("Fold every folder - Left arrow folds the selected one")
                        .clicked()
                    {
                        if let View::Folders { entries, .. } = &workspace.view {
                            workspace.collapsed = entries
                                .iter()
                                .filter(|e| e.directory)
                                .map(|e| e.relative.clone())
                                .collect();
                        }
                    }
                    if ui
                        .add(theme::button("Expand all"))
                        .on_hover_text("Unfold every folder - Right arrow unfolds the selected one")
                        .clicked()
                    {
                        workspace.collapsed.clear();
                    }
                }
            });
        });
    }

    fn file_workspace(&mut self, ui: &mut egui::Ui) {
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let n = self.workspace().pane_count().max(1);
        let gap = 6.0;
        let side = if area.width() > 1300.0 { 220.0 } else { 0.0 };
        let map = if self.workspace().show_map { 18.0 } else { 0.0 };
        let extras = [side, map].iter().filter(|w| **w > 0.0).count() as f32;
        let pane_w =
            ((area.width() - side - map - gap * (n as f32 - 1.0 + extras)) / n as f32).max(120.0);
        let pane_rect = |i: usize| {
            Rect::from_min_size(
                Pos2::new(area.left() + i as f32 * (pane_w + gap), area.top()),
                Vec2::new(pane_w, area.height()),
            )
        };
        let header_h = 30.0;
        let body_h = area.height() - header_h;

        // Row geometry shared by every pane so lines stay aligned and scrolling stays in sync.
        let font = FontId::monospace(12.5);
        let (line_h, char_w) = ui.fonts(|f| {
            (
                (f.row_height(&font) + 5.0).round(),
                f.layout_no_wrap("0".repeat(100), font.clone(), Color32::WHITE)
                    .size()
                    .x
                    / 100.0,
            )
        });
        let View::Files { comparison, .. } = &self.workspace().view else {
            return;
        };
        let max_line = comparison
            .rows
            .iter()
            .flat_map(|r| r.cells.iter().filter_map(|c| c.line))
            .max()
            .unwrap_or(0)
            + 1;
        let gutter = max_line.to_string().len().max(3) as f32 * char_w + 16.0;
        let tops: Vec<f32> = if self.wrap {
            // ponytail: wrap lays out every row each frame (egui caches galleys); fine to ~50k rows, prefix-sum cache if larger files matter.
            let wrap_w = (pane_w - gutter - 24.0).max(40.0);
            let mut y = 0.0;
            let mut tops = vec![0.0];
            for row in &comparison.rows {
                let h = row
                    .cells
                    .iter()
                    .filter_map(|c| c.text.as_ref())
                    .map(|t| {
                        ui.fonts(|f| {
                            f.layout(t.clone(), font.clone(), Color32::WHITE, wrap_w)
                                .rect
                                .height()
                        })
                    })
                    .fold(0.0, f32::max);
                y += (h + 5.0).max(line_h);
                tops.push(y);
            }
            tops
        } else {
            (0..=comparison.rows.len())
                .map(|i| i as f32 * line_h)
                .collect()
        };
        let total_h = *tops.last().unwrap_or(&0.0);

        let scroll_key = egui::Id::new(("qiff-scroll", self.workspace().id));
        let mut scroll_y: f32 = ui.data(|d| d.get_temp(scroll_key)).unwrap_or(0.0);
        if self.workspace().scroll_to_change {
            if let Some(row) = self
                .workspace()
                .selected_change
                .and_then(|c| comparison.changes.get(c))
                .map(|c| c.row)
            {
                scroll_y = (tops[row] - body_h * 0.3).max(0.0);
            }
            self.workspace_mut().scroll_to_change = false;
        }

        let mut new_scroll = None;
        let mut clicked = None;
        let mut take = None;
        let mut save_pane = None;
        let mut chunk = None;
        let mut edited_any = false;
        let mut edited_panes = Vec::new();
        for pane in 0..n {
            let rect = pane_rect(pane);
            let focused = self.workspace().focused_pane == pane;
            ui.painter().rect(
                rect,
                8.0,
                bg(),
                Stroke::new(
                    1.0_f32,
                    if focused {
                        pane_color(pane).gamma_multiply(0.7)
                    } else {
                        border()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h));
            ui.painter().rect_filled(
                header.shrink(1.0),
                egui::CornerRadius {
                    nw: 7,
                    ne: 7,
                    sw: 0,
                    se: 0,
                },
                if focused { raised() } else { surface() },
            );
            let (label, path, modified, labels) = {
                let View::Files { panes, .. } = &self.workspace().view else {
                    return;
                };
                let p = &panes[pane];
                (
                    p.label.clone(),
                    p.path.as_ref().map(|p| p.display().to_string()),
                    p.modified() && p.path.is_some(),
                    panes.iter().map(|p| p.label.clone()).collect::<Vec<_>>(),
                )
            };
            let on_disk = path.is_some();
            // Right to left: buttons and save state claim their space first, the name truncates into the rest.
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(header.shrink2(Vec2::new(6.0, 4.0)))
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    theme::compact(ui);
                    let has_change = self.workspace().selected_change.is_some();
                    ui.add_enabled_ui(has_change, |ui| {
                        ui.menu_button("Take…", |ui| {
                            ui.label(
                                RichText::new("Replace the selected change here with:")
                                    .size(11.0)
                                    .color(muted()),
                            );
                            for (source, source_label) in labels.iter().enumerate() {
                                if source == pane {
                                    continue;
                                }
                                if ui
                                    .button(
                                        RichText::new(source_label).color(ink(pane_color(source))),
                                    )
                                    .clicked()
                                {
                                    take = Some((source, pane));
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text(
                            "Copy the selected change from any other pane into this one",
                        );
                    });
                    // qiff never autosaves: say plainly whether this pane matches its file.
                    if modified {
                        if ui
                            .add(theme::primary("Save").min_size(Vec2::new(0.0, 20.0)))
                            .on_hover_text("Write this pane to its file - Ctrl+S")
                            .clicked()
                        {
                            save_pane = Some(pane);
                        }
                        ui.label(
                            RichText::new("● Unsaved")
                                .size(10.5)
                                .strong()
                                .color(ink(AMBER)),
                        )
                        .on_hover_text(
                            "Edited in qiff, not written to disk yet. qiff does not autosave.",
                        );
                    } else if on_disk {
                        ui.label(RichText::new("Saved").size(10.0).color(faint()))
                            .on_hover_text("Matches the file on disk");
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = ui.add(
                            egui::Label::new(
                                RichText::new(&label)
                                    .size(12.0)
                                    .strong()
                                    .color(ink(pane_color(pane))),
                            )
                            .sense(Sense::click())
                            .truncate(),
                        );
                        if name
                            .on_hover_text(path.unwrap_or_else(|| label.clone()))
                            .clicked()
                        {
                            self.workspace_mut().focused_pane = pane;
                        }
                    });
                },
            );
            let body = Rect::from_min_max(
                Pos2::new(rect.left() + 1.0, header.bottom()),
                rect.max - Vec2::splat(1.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(body)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let out = self.pane_body(ui, pane, n, &tops, line_h, gutter, char_w, scroll_y);
                    if (out.offset - scroll_y).abs() > 0.5 && new_scroll.is_none() {
                        new_scroll = Some(out.offset);
                    }
                    if let Some(change) = out.clicked {
                        clicked = Some((pane, change));
                    }
                    if out.focused {
                        clicked.get_or_insert((pane, None));
                    }
                    edited_any |= out.edited;
                    if out.edited {
                        edited_panes.push(pane);
                    }
                    if out.chunk.is_some() {
                        chunk = out.chunk;
                    }
                },
            );
        }
        let mut x = area.left() + n as f32 * (pane_w + gap);
        if map > 0.0 {
            let map_rect =
                Rect::from_min_size(Pos2::new(x, area.top() + header_h), Vec2::new(map, body_h));
            if let Some(y) = self.overview_map(ui, map_rect, &tops, scroll_y, body_h) {
                new_scroll = Some(y);
            }
            x += map + gap;
        }
        if side > 0.0 {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(Rect::from_min_size(
                    Pos2::new(x, area.top()),
                    Vec2::new(side, area.height()),
                )),
                |ui| self.change_list(ui),
            );
        }
        if let Some(y) = new_scroll {
            ui.data_mut(|d| {
                d.insert_temp(scroll_key, y.clamp(0.0, (total_h - body_h + 40.0).max(0.0)))
            });
            ui.ctx().request_repaint();
        }
        if let Some((pane, change)) = clicked {
            let workspace = self.workspace_mut();
            workspace.focused_pane = pane;
            if change.is_some() {
                workspace.selected_change = change;
            }
        }
        if edited_any {
            let now = ui.input(|i| i.time);
            let workspace = self.workspace_mut();
            workspace.last_activity = now.max(0.001);
            for pane in edited_panes {
                workspace.typed(pane, now);
            }
        }
        match chunk {
            Some(Chunk::Copy { change, from, to }) => {
                self.workspace_mut().selected_change = Some(change);
                self.workspace_mut().focused_pane = to;
                self.replace(from, to);
            }
            Some(Chunk::Drop { change, pane }) => self.drop_block(change, pane),
            None => {}
        }
        if let Some(pane) = save_pane {
            self.workspace_mut().focused_pane = pane;
            let ctx = ui.ctx().clone();
            self.action(Action::Save, &ctx);
        }
        if let Some((source, destination)) = take {
            self.workspace_mut().focused_pane = destination;
            self.replace(source, destination);
        }
    }

    /// One pane: diff-colored row grid underneath, live editor on top (read-only view when wrapping), chunk actions above both.
    #[allow(clippy::too_many_arguments)]
    fn pane_body(
        &mut self,
        ui: &mut egui::Ui,
        pane: usize,
        panes_total: usize,
        tops: &[f32],
        line_h: f32,
        gutter: f32,
        char_w: f32,
        scroll_y: f32,
    ) -> PaneOut {
        let query = if self.find_open {
            self.find_text.to_lowercase()
        } else {
            String::new()
        };
        let wrap = self.wrap;
        let workspace = &mut self.workspaces[self.active];
        let (ws_id, selected, generation, busy) = (
            workspace.id,
            workspace.selected_change,
            workspace.generation,
            workspace.busy,
        );
        let View::Files { panes, comparison } = &mut workspace.view else {
            return PaneOut::default();
        };
        let comparison: &qiff::diff::FileComparison = comparison;
        let buffer = &mut panes[pane].text;
        let rows = &comparison.rows;
        let width = ui.available_width();
        // Text width comes from last frame's cached galley; scanning the buffer every frame is O(file size).
        let cache_id = egui::Id::new(("qiff-galley", ws_id, pane));
        let text_w = ui
            .data(|d| d.get_temp::<GalleyCache>(cache_id))
            .map(|c| c.2.size().x)
            .unwrap_or_else(|| buffer.lines().map(str::len).max().unwrap_or(0) as f32 * char_w);
        let content_w = if wrap {
            width
        } else {
            (gutter + 24.0 + text_w).max(width)
        };
        let font = FontId::monospace(12.5);
        let mut out = PaneOut::default();
        let scroll = egui::ScrollArea::both()
            .id_salt(("qiff-pane", ws_id, pane))
            .auto_shrink([false, false])
            .animated(false)
            .vertical_scroll_offset(scroll_y)
            .show_viewport(ui, |ui, view| {
                ui.set_min_size(Vec2::new(content_w, *tops.last().unwrap_or(&0.0)));
                let origin = ui.max_rect().min;
                let painter = ui.painter().clone();
                let first = tops.partition_point(|t| *t <= view.min.y).saturating_sub(1);
                for index in first..rows.len() {
                    if tops[index] > view.max.y {
                        break;
                    }
                    let row = &rows[index];
                    let Some(cell) = row.cells.get(pane) else {
                        continue;
                    };
                    let rect = Rect::from_min_size(
                        origin + Vec2::new(0.0, tops[index]),
                        Vec2::new(content_w, tops[index + 1] - tops[index]),
                    );
                    let tint = state_tint(cell.state);
                    if cell.state == CellState::Missing {
                        painter.rect_filled(rect, 0.0, tint.gamma_multiply(0.08));
                    } else if cell.state != CellState::Same {
                        painter.rect_filled(rect, 0.0, tint.gamma_multiply(0.14));
                    }
                    // Lines that differ from pane A but are identical here are still part of the change.
                    else if row.change.is_some() {
                        painter.rect_filled(rect, 0.0, AMBER.gamma_multiply(0.05));
                    }
                    let content = cell.text.as_deref().unwrap_or("");
                    if !query.is_empty() && content.to_lowercase().contains(&query) {
                        painter.rect_filled(rect, 0.0, AMBER.gamma_multiply(0.30));
                    }
                    if row.change.is_some() && row.change == selected {
                        painter.rect_filled(rect, 0.0, ACCENT.gamma_multiply(0.10));
                        painter.rect_filled(
                            Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())),
                            0.0,
                            pane_color(pane),
                        );
                    }
                    if !wrap {
                        // ponytail: monospace column math; tabs / wide glyphs shift highlights, measure the galley if that matters.
                        for &(start, end) in &cell.spans {
                            if end > content.len()
                                || !content.is_char_boundary(start)
                                || !content.is_char_boundary(end)
                            {
                                continue;
                            }
                            let x = rect.left()
                                + gutter
                                + content[..start].chars().count() as f32 * char_w;
                            let w = content[start..end].chars().count() as f32 * char_w;
                            painter.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(x, rect.top() + 1.0),
                                    Vec2::new(w, line_h - 2.0),
                                ),
                                2.0,
                                tint.gamma_multiply(0.38),
                            );
                        }
                    }
                    if let Some(line) = cell.line {
                        painter.text(
                            Pos2::new(rect.left() + gutter - 8.0, rect.top() + 3.0),
                            egui::Align2::RIGHT_TOP,
                            (line + 1).to_string(),
                            FontId::monospace(11.0),
                            faint(),
                        );
                    }
                    if wrap && !content.is_empty() {
                        let mut job =
                            line_job(content, &cell.spans, tint, &font, None, egui::Align::TOP);
                        job.wrap.max_width = (width - gutter - 24.0).max(40.0);
                        painter.galley(
                            Pos2::new(rect.left() + gutter, rect.top() + 3.0),
                            painter.layout_job(job),
                            text(),
                        );
                    }
                    if wrap
                        && ui
                            .interact(rect, ui.id().with(("row", index)), Sense::click())
                            .clicked()
                    {
                        out.clicked = Some(row.change);
                    }
                }
                if !wrap {
                    // Per buffer line: its comparison row and how many filler rows follow it, so the editor lines up with the other panes.
                    let mut lead = 0usize;
                    let mut info: Vec<(Option<usize>, usize)> = Vec::new();
                    let mut last = None;
                    for (index, row) in rows.iter().enumerate() {
                        match row.cells.get(pane).and_then(|c| c.line) {
                            Some(line) => {
                                if info.len() <= line {
                                    info.resize(line + 1, (None, 0));
                                }
                                info[line].0 = Some(index);
                                last = Some(line);
                            }
                            None => match last {
                                Some(line) => info[line].1 += 1,
                                None => lead += 1,
                            },
                        }
                    }
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                        // Cheap key plus a memcmp of the text: hashing a large buffer every frame was the main cost.
                        let key = {
                            use std::hash::{Hash, Hasher};
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            (generation, busy, line_h.to_bits(), text().to_array()).hash(&mut h);
                            h.finish()
                        };
                        if let Some(cache) = ui.data(|d| d.get_temp::<GalleyCache>(cache_id)) {
                            if cache.1 == key && cache.0 == buf.as_str() {
                                return cache.2.clone();
                            }
                        }
                        let mut job = egui::text::LayoutJob::default();
                        job.wrap.max_width = f32::INFINITY;
                        let fill0 = info.first().map_or(0, |i| i.1);
                        job.first_row_min_height = line_h * (1 + lead + fill0) as f32;
                        for (line, piece) in buf.as_str().split_inclusive('\n').enumerate() {
                            let (row, fill) = info.get(line).copied().unwrap_or((None, 0));
                            let height = Some(line_h * (1 + fill) as f32);
                            let valign = if line == 0 {
                                egui::Align::BOTTOM
                            } else {
                                egui::Align::TOP
                            };
                            let body = piece.strip_suffix('\n').unwrap_or(piece);
                            let body = body.strip_suffix('\r').unwrap_or(body);
                            let _ = (row, body);
                            let mut sub =
                                line_job(piece, &[], Color32::TRANSPARENT, &font, height, valign);
                            job.sections
                                .extend(sub.sections.drain(..).map(|mut section| {
                                    section.byte_range = section.byte_range.start + job.text.len()
                                        ..section.byte_range.end + job.text.len();
                                    section
                                }));
                            job.text.push_str(piece);
                        }
                        if job.text.is_empty() {
                            job.append(
                                "",
                                0.0,
                                egui::TextFormat {
                                    font_id: font.clone(),
                                    line_height: Some(line_h),
                                    ..Default::default()
                                },
                            );
                        }
                        let galley = ui.fonts(|f| f.layout_job(job));
                        ui.data_mut(|d| {
                            d.insert_temp::<GalleyCache>(
                                cache_id,
                                std::sync::Arc::new((buf.as_str().to_owned(), key, galley.clone())),
                            )
                        });
                        galley
                    };
                    let editor = egui::TextEdit::multiline(buffer)
                        .id_salt(("qiff-editor", ws_id, pane))
                        .font(font.clone())
                        .frame(false)
                        .lock_focus(true)
                        .desired_width(content_w - gutter - 8.0)
                        .desired_rows(1)
                        .margin(egui::Margin {
                            left: gutter.min(127.0) as i8,
                            right: 8,
                            top: 3,
                            bottom: 0,
                        })
                        .layouter(&mut layouter)
                        .show(ui);
                    out.edited = editor.response.changed();
                    out.focused = editor.response.has_focus();
                    if editor.response.clicked() {
                        if let Some(range) = editor.cursor_range {
                            let line = buffer
                                .chars()
                                .take(range.primary.index)
                                .filter(|c| *c == '\n')
                                .count();
                            out.clicked = Some(
                                info.get(line)
                                    .and_then(|i| i.0)
                                    .and_then(|r| rows[r].change),
                            );
                        }
                    }
                }
                out.chunk = chunk_actions(
                    ui,
                    origin,
                    view,
                    tops,
                    line_h,
                    comparison,
                    pane,
                    panes_total,
                    selected,
                );
            });
        out.offset = scroll.state.offset.y;
        out
    }

    /// Thin change map: markers for every change, a box for the visible region; click to jump.
    fn overview_map(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        tops: &[f32],
        scroll_y: f32,
        view_h: f32,
    ) -> Option<f32> {
        let total = tops.last().copied().unwrap_or(0.0).max(1.0);
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, surface());
        let View::Files { comparison, .. } = &self.workspace().view else {
            return None;
        };
        let selected = self.workspace().selected_change;
        for (index, change) in comparison.changes.iter().enumerate() {
            let end = comparison
                .rows
                .iter()
                .skip(change.row)
                .take_while(|r| r.change == Some(index))
                .count();
            let y0 = rect.top() + tops[change.row] / total * rect.height();
            let y1 =
                rect.top() + tops[(change.row + end).min(tops.len() - 1)] / total * rect.height();
            let color = if selected == Some(index) {
                ACCENT
            } else {
                AMBER.gamma_multiply(0.75)
            };
            painter.rect_filled(
                Rect::from_x_y_ranges(rect.x_range().shrink(3.0), y0..=y1.max(y0 + 2.0)),
                1.5,
                color,
            );
        }
        let v0 = rect.top() + scroll_y / total * rect.height();
        let v1 = rect.top() + ((scroll_y + view_h) / total).min(1.0) * rect.height();
        painter.rect_stroke(
            Rect::from_x_y_ranges(rect.x_range(), v0..=v1),
            3.0,
            Stroke::new(1.0_f32, muted()),
            egui::StrokeKind::Inside,
        );
        let response = ui
            .interact(
                rect,
                egui::Id::new(("qiff-map", self.workspace().id)),
                Sense::click_and_drag(),
            )
            .on_hover_text("Overview - click to jump");
        let pointer = response
            .interact_pointer_pos()
            .filter(|_| response.clicked() || response.dragged())?;
        Some(((pointer.y - rect.top()) / rect.height() * total - view_h / 2.0).max(0.0))
    }

    fn change_list(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(surface())
            .stroke(Stroke::new(1.0_f32, border()))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.label(RichText::new("Changes").size(12.0).strong().color(text()));
                ui.add_space(4.0);
                let mut selected = None;
                let rows = self.change_rows();
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical()
                    .id_salt(("qiff-changes", self.workspace().id))
                    .auto_shrink([false, false])
                    .show_rows(ui, 48.0, rows.len(), |ui, range| {
                        for change in &rows[range] {
                            let current = self.workspace().selected_change == Some(change.index);
                            let response = egui::Frame::new()
                                .fill(if current {
                                    raised()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(6.0)
                                .inner_margin(7.0)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.set_height(34.0); // fixed row height so show_rows only builds visible entries
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{:02}", change.index + 1))
                                                .size(11.0)
                                                .strong()
                                                .color(if current { ink(ACCENT) } else { muted() }),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{} line{}",
                                                change.count,
                                                if change.count == 1 { "" } else { "s" }
                                            ))
                                            .size(10.0)
                                            .color(muted()),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                for (index, present) in
                                                    change.panes.iter().enumerate().rev()
                                                {
                                                    let (rect, _) = ui.allocate_exact_size(
                                                        Vec2::splat(9.0),
                                                        Sense::hover(),
                                                    );
                                                    ui.painter().circle_filled(
                                                        rect.center(),
                                                        3.0,
                                                        if *present {
                                                            pane_color(index)
                                                        } else {
                                                            border()
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(change.preview.trim())
                                                .monospace()
                                                .size(11.0)
                                                .color(if current { text() } else { muted() }),
                                        )
                                        .truncate(),
                                    );
                                })
                                .response
                                .interact(Sense::click());
                            if response.clicked() {
                                selected = Some(change.index);
                            }
                        }
                    });
                if let Some(index) = selected {
                    self.workspace_mut().selected_change = Some(index);
                    self.workspace_mut().scroll_to_change = true;
                }
            });
    }

    /// One tree for all folders (folders fold), one state column per input. Only visible rows are built.
    fn folder_workspace(&mut self, ui: &mut egui::Ui) {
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
            let (col_w, status_w, row_h) = (92.0, 120.0, 24.0);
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
                                let (label, color) = if !differing {
                                    ("Identical", TEAL)
                                } else if missing {
                                    ("Missing / added", ACCENT)
                                } else if entry.directory {
                                    ("Contains changes", AMBER)
                                } else {
                                    ("Content differs", AMBER)
                                };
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

    fn saved_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(bg())
                    .inner_margin(egui::Margin::symmetric(42, 25)),
            )
            .show(ctx, |ui| {
                self.top_header(ui);
                ui.add_space(50.0);
                ui.label(RichText::new("Your comparisons").size(24.0).strong());
                ui.add_space(9.0);
                ui.label(
                    RichText::new("Open workspaces from this session.")
                        .size(13.0)
                        .color(muted()),
                );
                ui.add_space(30.0);
                let mut select = None;
                for (index, workspace) in self.workspaces.iter().enumerate() {
                    egui::Frame::new()
                        .fill(surface())
                        .stroke(Stroke::new(1.0_f32, border()))
                        .corner_radius(9.0)
                        .inner_margin(18.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::add(
                                    ui,
                                    if workspace.kind() == InputKind::Files {
                                        Icon::Compare
                                    } else {
                                        Icon::Folder
                                    },
                                    26.0,
                                    ACCENT,
                                );
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&workspace.title).size(14.0).strong());
                                    ui.label(
                                        RichText::new(format!(
                                            "{} inputs · {} differences",
                                            workspace.pane_count(),
                                            workspace.change_count()
                                        ))
                                        .size(11.0)
                                        .color(muted()),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add(theme::button("Open")).clicked() {
                                        select = Some(index);
                                    }
                                });
                            });
                        });
                    ui.add_space(12.0);
                }
                if let Some(index) = select {
                    self.active = index;
                    self.nav = Nav::Compare;
                }
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(29.0)
            .frame(
                egui::Frame::new()
                    .fill(rail())
                    .inner_margin(egui::Margin::symmetric(18, 0)),
            )
            .show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.horizontal(|ui| {
                        let busy = self.workspace().busy;
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot.center(),
                            3.5,
                            if busy { AMBER } else { TEAL },
                        );
                        ui.label(
                            RichText::new(if busy { "Comparing…" } else { "Ready" })
                                .size(11.0)
                                .color(muted()),
                        );
                        ui.separator();
                        let unsaved = self.workspace().unsaved();
                        if unsaved > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{unsaved} unsaved pane{} · no autosave, Ctrl+S saves",
                                    if unsaved == 1 { "" } else { "s" }
                                ))
                                .size(11.0)
                                .color(ink(AMBER)),
                            );
                        } else {
                            ui.label(RichText::new("All changes saved").size(11.0).color(muted()));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new("Keyboard shortcuts")
                                            .size(11.0)
                                            .color(muted()),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                self.shortcuts = true;
                            }
                            ui.label(
                                RichText::new(concat!("qiff ", env!("CARGO_PKG_VERSION")))
                                    .size(11.0)
                                    .color(muted()),
                            );
                        });
                    });
                });
            });
        if let Some((message, _)) = self.message.clone() {
            egui::Area::new(egui::Id::new("toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -45.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(raised())
                        .stroke(Stroke::new(1.0_f32, border()))
                        .corner_radius(9.0)
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.label(RichText::new(message).size(12.0).color(text()));
                        });
                });
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.preferences {
            let mut open = true;
            egui::Window::new("Preferences").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.set_min_width(390.0);
                ui.label(RichText::new("Make the workspace comfortable.").size(13.0).color(muted()));
                ui.add_space(18.0);
                if ui.checkbox(&mut self.light, "Use a light interface").changed() { theme::configure(ctx, self.light); }
                ui.checkbox(&mut self.wrap, "Wrap long text lines");
                let mut map = self.workspace().show_map;
                if ui.checkbox(&mut map, "Show change overview").changed() { self.workspace_mut().show_map = map; }
                ui.add_space(10.0);
                ui.label(RichText::new("Changes are calculated on a background worker. Text files up to 16 MB are supported; binary files and symbolic links are skipped safely.").size(11.0).color(muted()));
            });
            self.preferences = open;
            theme::configure(ctx, self.light);
        }
        if let Some(pending) = self.pending {
            let (what, verb) = match pending {
                Pending::Close(id) => (
                    self.workspaces
                        .iter()
                        .find(|w| w.id == id)
                        .map_or(String::new(), |w| w.title.clone()),
                    "closing",
                ),
                Pending::Reload(id) => (
                    self.workspaces
                        .iter()
                        .find(|w| w.id == id)
                        .map_or(String::new(), |w| w.title.clone()),
                    "reloading",
                ),
                Pending::Quit => (String::new(), "quitting"),
            };
            let headline = match pending {
                Pending::Quit => match self.workspaces.iter().map(|w| w.unsaved()).sum::<usize>() {
                    1 => "1 pane has unsaved changes.".to_owned(),
                    n => format!("{n} panes have unsaved changes."),
                },
                _ => format!("“{what}” has unsaved changes."),
            };
            let mut answer = None;
            egui::Window::new("Unsaved changes")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_min_width(380.0);
                    ui.label(RichText::new(headline).size(13.0).color(text()));
                    ui.label(
                        RichText::new(format!("Save them before {verb}?"))
                            .size(12.0)
                            .color(muted()),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary("Save")).clicked() {
                            answer = Some(Some(true));
                        }
                        if ui.add(theme::button("Don't save")).clicked() {
                            answer = Some(Some(false));
                        }
                        if ui.add(theme::button("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            answer = Some(None);
                        }
                    });
                });
            match answer {
                Some(Some(save)) => self.resolve_pending(save, ctx),
                Some(None) => self.pending = None,
                None => {}
            }
        }
        if self.find_open {
            egui::Window::new("Find in this comparison")
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 115.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if self.workspace().kind() == InputKind::Folders {
                            self.find_text = self.workspace().query.clone();
                        }
                        let hint = if self.workspace().kind() == InputKind::Folders {
                            "Find files… e.g. *.rs, src/*test*"
                        } else {
                            "Find text…"
                        };
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.find_text)
                                .hint_text(hint)
                                .desired_width(270.0),
                        );
                        if response.changed() && self.find_text.trim().eq_ignore_ascii_case("qiff")
                        {
                            self.find_text.clear();
                            let on = theme::toggle_d1ff();
                            self.toast(if on {
                                "d1ff mode: 00d1ff · d1ff00 · 1ff00d · ff00d1"
                            } else {
                                "Back to the feathers"
                            });
                        }
                        if response.changed() && self.workspace().kind() == InputKind::Folders {
                            self.workspace_mut().query = self.find_text.clone();
                        }
                        response.request_focus();
                        if ui.button("Close").clicked() {
                            self.find_open = false;
                            self.find_text.clear();
                            self.workspace_mut().query.clear();
                        }
                    });
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(if self.workspace().kind() == InputKind::Folders {
                            "Lists matching files and folders. * matches anything, ? one character."
                        } else {
                            "Matching lines are highlighted. F3 and Shift+F3 move between changes."
                        })
                        .size(10.0)
                        .color(muted()),
                    );
                });
        }
        if self.shortcuts {
            let mut open = true;
            egui::Window::new("Keyboard shortcuts")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(410.0);
                    for (key, description) in [
                        ("Alt + Up / Down", "Previous / next difference"),
                        ("Alt + Left / Right", "Copy change to adjacent pane"),
                        ("Alt + PgUp / PgDn", "Previous / next pane"),
                        ("Ctrl + S", "Save focused pane"),
                        ("Ctrl + Shift + S", "Save focused pane as"),
                        ("Ctrl + N", "New comparison"),
                        ("Ctrl + R or F5", "Reload from disk"),
                        ("Ctrl + F", "Find text"),
                        ("F9", "Show or hide overview map"),
                        ("Ctrl + W", "Close workspace"),
                        ("Ctrl + Z", "Undo (block actions and typing)"),
                        ("Ctrl + Shift + Z / Ctrl + Y", "Redo"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(key).monospace().color(ink(ACCENT)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(description);
                            });
                        });
                        ui.add_space(5.0);
                    }
                });
            self.shortcuts = open;
        }
        if self.screenshot && self.captured {
            for event in &ctx.input(|i| i.raw.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    if let Ok(path) = std::env::var("QIFF_SCREENSHOT_TO") {
                        match image::save_buffer(
                            &path,
                            image.as_raw(),
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        ) {
                            Ok(()) => {
                                eprintln!("Qiff screenshot saved to {path}");
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(error) => {
                                eprintln!("Qiff couldn't save screenshot: {error}");
                                std::process::exit(1);
                            }
                        }
                    }
                }
            }
        }
    }
}
