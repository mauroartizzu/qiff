use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Left,
    Right,
    Compare,
    Folder,
    Settings,
    Reload,
    Search,
    Up,
    Down,
    Plus,
    File,
    Check,
    Difference,
}

/// Font-independent icons: small, consistent vector marks, never emoji glyphs.
pub fn paint(ui: &mut egui::Ui, icon: Icon, rect: Rect, color: Color32) {
    let p = ui.painter();
    let s = rect.width().min(rect.height()) / 24.0;
    let at = |x: f32, y: f32| {
        Pos2::new(
            rect.center().x + (x - 12.0) * s,
            rect.center().y + (y - 12.0) * s,
        )
    };
    let line = |a: Pos2, b: Pos2| p.line_segment([a, b], Stroke::new((1.6 * s).max(1.0), color));
    let circle = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * s, Stroke::new((1.5 * s).max(1.0), color))
    };
    match icon {
        Icon::Compare => {
            for (y, start, end) in [(6.0, 4.0, 20.0), (12.0, 7.0, 17.0), (18.0, 4.0, 20.0)] {
                line(at(start, y), at(end, y));
            }
            for (x, y) in [(4.0, 6.0), (20.0, 18.0)] {
                p.circle_filled(at(x, y), 2.1 * s, color);
            }
        }
        Icon::Folder => {
            let points = vec![
                at(3.0, 6.0),
                at(9.0, 6.0),
                at(11.0, 8.5),
                at(21.0, 8.5),
                at(19.0, 19.0),
                at(3.0, 19.0),
                at(3.0, 6.0),
            ];
            p.add(Shape::line(points, Stroke::new((1.5 * s).max(1.0), color)));
        }
        Icon::Settings => {
            circle(12.0, 12.0, 3.2);
            circle(12.0, 12.0, 7.2);
            for (a, b) in [
                ((12.0, 2.0), (12.0, 4.0)),
                ((12.0, 20.0), (12.0, 22.0)),
                ((2.0, 12.0), (4.0, 12.0)),
                ((20.0, 12.0), (22.0, 12.0)),
            ] {
                line(at(a.0, a.1), at(b.0, b.1));
            }
        }
        Icon::Reload => {
            p.add(Shape::line(
                vec![
                    at(5.0, 10.0),
                    at(7.0, 6.0),
                    at(12.0, 4.0),
                    at(17.0, 6.0),
                    at(20.0, 10.0),
                ],
                Stroke::new((1.6 * s).max(1.0), color),
            ));
            p.add(Shape::line(
                vec![
                    at(19.0, 14.0),
                    at(17.0, 18.0),
                    at(12.0, 20.0),
                    at(7.0, 18.0),
                    at(4.0, 14.0),
                ],
                Stroke::new((1.6 * s).max(1.0), color),
            ));
            line(at(5.0, 4.0), at(5.0, 10.0));
            line(at(5.0, 10.0), at(11.0, 10.0));
            line(at(19.0, 20.0), at(19.0, 14.0));
            line(at(19.0, 14.0), at(13.0, 14.0));
        }
        Icon::Search => {
            circle(10.5, 10.5, 6.0);
            line(at(15.0, 15.0), at(21.0, 21.0));
        }
        Icon::Up | Icon::Down => {
            let sign = if icon == Icon::Up { 1.0 } else { -1.0 };
            let y = |v: f32| 12.0 + (v - 12.0) * sign;
            line(at(12.0, y(4.0)), at(12.0, y(20.0)));
            line(at(5.0, y(11.0)), at(12.0, y(4.0)));
            line(at(12.0, y(4.0)), at(19.0, y(11.0)));
        }
        Icon::Left | Icon::Right => {
            let sign = if icon == Icon::Left { 1.0 } else { -1.0 };
            let x = |v: f32| 12.0 + (v - 12.0) * sign;
            line(at(x(4.0), 12.0), at(x(20.0), 12.0));
            line(at(x(11.0), 5.0), at(x(4.0), 12.0));
            line(at(x(4.0), 12.0), at(x(11.0), 19.0));
        }
        Icon::Plus => {
            line(at(5.0, 12.0), at(19.0, 12.0));
            line(at(12.0, 5.0), at(12.0, 19.0));
        }
        Icon::File => {
            p.add(Shape::line(
                vec![
                    at(6.0, 3.0),
                    at(14.0, 3.0),
                    at(19.0, 8.0),
                    at(19.0, 21.0),
                    at(6.0, 21.0),
                    at(6.0, 3.0),
                ],
                Stroke::new((1.4 * s).max(1.0), color),
            ));
            line(at(14.0, 3.0), at(14.0, 8.0));
            line(at(14.0, 8.0), at(19.0, 8.0));
        }
        Icon::Check => {
            line(at(4.0, 12.0), at(10.0, 18.0));
            line(at(10.0, 18.0), at(20.0, 6.0));
        }
        Icon::Difference => {
            line(at(5.0, 6.0), at(19.0, 18.0));
            line(at(5.0, 18.0), at(19.0, 6.0));
        }
    }
}

pub fn add(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, icon, rect, color);
    response
}

pub fn button(ui: &mut egui::Ui, icon: Icon, tooltip: &str) -> egui::Response {
    let button = egui::Button::new("")
        .fill(ui.visuals().widgets.inactive.bg_fill)
        .stroke(ui.visuals().widgets.inactive.bg_stroke)
        .corner_radius(crate::theme::RADIUS)
        .min_size(Vec2::new(30.0, crate::theme::BUTTON_H));
    let response = ui.add(button).on_hover_text(tooltip);
    let rect = Rect::from_center_size(response.rect.center(), Vec2::splat(17.0));
    paint(ui, icon, rect, ui.visuals().text_color());
    response
}
