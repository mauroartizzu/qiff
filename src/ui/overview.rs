use crate::app::*;
use eframe::egui::{self, Rect, Sense, Stroke};
use qiff::{model::View, theme::*};

impl QiffApp {
    /// Thin change map: markers for every change, a box for the visible region; click to jump.
    pub(crate) fn overview_map(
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
}
