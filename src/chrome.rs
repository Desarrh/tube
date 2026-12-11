//! Habillage proche de YouTube : couleurs, barre du haut, barre latérale (avec les chaînes
//! suivies), catégories de l'accueil, avatars et boutons en pastille.
use crate::app::{App, Login, View};
use egui::{Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use socle::icons::{self, Icon as Ic};
use socle::theme::{Palette, hex};
use socle::tr;

pub const RED: Color32 = Color32::from_rgb(0xFF, 0x00, 0x33);

/// Les gris neutres de YouTube à la place des thèmes communs aux autres applis.
pub fn palette(dark: bool) -> Palette {
    let mut p = socle::theme::palette(dark);
    let c = if dark {
        [0x0F0F0F, 0x1F1F1F, 0x272727, 0x303030, 0xF1F1F1, 0xAAAAAA, 0x3EA6FF, 0x0F0F0F, 0x3A3A3A, 0x121212]
    } else {
        [0xFFFFFF, 0xF2F2F2, 0xEDEDED, 0xDDDDDD, 0x0F0F0F, 0x606060, 0x065FD4, 0xFFFFFF, 0xE0E0E0, 0xFFFFFF]
    }
    .map(hex);
    let [bg, side, soft, border, text, muted, accent, on_accent, sel, code] = c;
    (p.bg, p.chrome, p.surface, p.side, p.soft, p.hover_bg, p.border) = (bg, bg, bg, side, soft, soft, border);
    (p.text, p.muted, p.accent, p.on_accent, p.sel_bg, p.code) = (text, muted, accent, on_accent, sel, code);
    p
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// Bouton en pastille. `strong` : fond clair sur sombre (S'abonner, catégorie choisie).
pub fn pill(ui: &mut Ui, p: &Palette, text: &str, strong: bool) -> egui::Response {
    let t = RichText::new(text).font(bold(13.5)).color(if strong { p.bg } else { p.text });
    ui.add(egui::Button::new(t).fill(if strong { p.text } else { p.soft }).stroke(Stroke::NONE).corner_radius(CornerRadius::same(18)).min_size(vec2(0.0, 34.0)))
}

impl App {
    /// Photo ronde d'une chaîne ; en attendant (ou sans adresse), un rond coloré avec l'initiale.
    pub fn avatar(&mut self, ui: &mut Ui, center: egui::Pos2, radius: f32, name: &str, url: &str) {
        let r = Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0));
        if let Some((t, _)) = self.thumbs.get(url, 0) {
            egui::Image::new(egui::load::SizedTexture::new(t.id(), t.size_vec2())).corner_radius(CornerRadius::same(radius as u8)).paint_at(ui, r);
            return;
        }
        const COLS: [u32; 7] = [0xC24E4E, 0x4E86C2, 0x4EA86B, 0xB07A2E, 0x8A5CC2, 0x2E9C9C, 0xB84E8E];
        let k = name.bytes().map(usize::from).sum::<usize>() % COLS.len();
        ui.painter().circle_filled(center, radius, hex(COLS[k]));
        let initial = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        ui.painter().text(center, Align2::CENTER_CENTER, initial, FontId::proportional(radius * 1.05), Color32::WHITE);
    }

    pub fn draw_toolbar(&mut self, ui: &mut Ui) {
        let p = self.pal;
        egui::Panel::top("toolbar").frame(Frame::new().fill(p.chrome).inner_margin(Margin::symmetric(16, 10))).show(ui, |ui| {
            let full = ui.available_width();
            let (bar, _) = ui.allocate_exact_size(vec2(full, 40.0), Sense::hover());
            let cy = bar.center().y;
            let button = |ui: &mut Ui, x: f32, id: &str, ic: Ic, tip: &str, enabled: bool| {
                let r = Rect::from_center_size(pos2(x, cy), vec2(38.0, 38.0));
                let resp = ui.interact(r, Id::new(id), if enabled { Sense::click() } else { Sense::hover() });
                if enabled && resp.hovered() {
                    ui.painter().circle_filled(r.center(), 19.0, p.soft);
                }
                icons::paint(ui.painter(), r.shrink(8.0), ic, if enabled { p.text } else { p.muted.gamma_multiply(0.4) });
                resp.on_hover_text(tip)
            };
            // gauche : menu, logo, retour
            let menu = Rect::from_center_size(pos2(bar.left() + 19.0, cy), vec2(38.0, 38.0));
            let m = ui.interact(menu, Id::new("t_menu"), Sense::click());
            if m.hovered() {
                ui.painter().circle_filled(menu.center(), 19.0, p.soft);
            }
            for i in -1..=1 {
                ui.painter().hline(menu.center().x - 9.0..=menu.center().x + 9.0, cy + i as f32 * 6.0, Stroke::new(1.6, p.text));
            }
            if m.clicked() {
                self.s.side_open = !self.s.side_open;
            }
            let logo = Rect::from_min_size(pos2(bar.left() + 52.0, cy - 11.0), vec2(31.0, 22.0));
            ui.painter().rect_filled(logo, CornerRadius::same(6), RED);
            let c = logo.center();
            ui.painter().add(egui::Shape::convex_polygon(vec![c + vec2(-4.0, -6.0), c + vec2(7.0, 0.0), c + vec2(-4.0, 6.0)], Color32::WHITE, Stroke::NONE));
            let name = ui.painter().text(pos2(logo.right() + 6.0, cy), Align2::LEFT_CENTER, "Tube", bold(19.0), p.text);
            let l = ui.interact(logo.union(name), Id::new("logo"), Sense::click());
            if l.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if l.on_hover_text(tr!("Accueil")).clicked() {
                if self.view == View::Home {
                    self.scroll_to_top = true;
                    self.refresh();
                }
                self.go(View::Home);
            }
            let can_back = !self.back.is_empty();
            if button(ui, name.right() + 36.0, "t_back", Ic::Back, tr!("Retour (Alt+← ou bouton arrière de la souris)"), can_back).clicked() {
                self.go_back();
            }
            if button(ui, name.right() + 76.0, "t_refresh", Ic::Refresh, tr!("Actualiser (F5)"), true).clicked() {
                self.refresh();
            }
            // droite : compte, réglages, thème, aide
            let mut x = bar.right() - 19.0;
            let (dot, tip) = match self.login {
                Login::Ok => (p.add, tr!("● connecté")),
                Login::Skipped => (p.muted, tr!("○ sans compte")),
                _ => (p.live, tr!("○ non connecté")),
            };
            let me = Rect::from_center_size(pos2(x, cy), vec2(34.0, 34.0));
            let mr = ui.interact(me, Id::new("t_me"), Sense::click());
            ui.painter().circle_filled(me.center(), 15.0, p.soft);
            ui.painter().circle_filled(me.center(), 5.0, dot);
            if mr.on_hover_text(tip).clicked() {
                self.go(View::Settings);
            }
            x -= 46.0;
            if button(ui, x, "t_set", Ic::Settings, tr!("Réglages"), true).clicked() {
                self.go(View::Settings);
            }
            x -= 42.0;
            let theme = if self.s.dark { Ic::Sun } else { Ic::Moon };
            if button(ui, x, "t_theme", theme, tr!("Thème clair / sombre"), true).clicked() {
                let d = !self.s.dark;
                self.set_dark(d);
            }
            x -= 42.0;
            if button(ui, x, "t_help", Ic::Help, tr!("Raccourcis (F1)"), true).clicked() {
                self.help = true;
            }
            // centre : recherche
            let left_end = name.right() + 100.0;
            let right_start = x - 28.0;
            let w = (right_start - left_end - 20.0).clamp(160.0, 600.0);
            let sx = (bar.center().x - w / 2.0).clamp(left_end, (right_start - w).max(left_end));
            let area = Rect::from_min_size(pos2(sx, bar.top() + 4.0), vec2(w, 34.0));
            let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)));
            self.draw_search(&mut sui, w);
        });
    }

    /// Barre du haut des onglets : affichée seulement quand il y en a plusieurs.
    pub fn show_tabs(&self) -> bool {
        self.tabs.len() > 1
    }

    pub fn draw_sidebar(&mut self, ui: &mut Ui) {
        let p = self.pal;
        egui::Panel::left("side").resizable(false).exact_size(232.0).frame(Frame::new().fill(p.chrome).inner_margin(Margin { left: 12, right: 6, top: 6, bottom: 6 })).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("side_scroll").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let entries: [(View, Ic, &str); 5] = [
                    (View::Home, Ic::Home, tr!("Accueil")),
                    (View::Subs, Ic::Subs, tr!("Abonnements")),
                    (View::History, Ic::History, tr!("Historique")),
                    (View::Later, Ic::Clock, tr!("À regarder plus tard")),
                    (View::Playlists, Ic::Playlist, tr!("Playlists")),
                ];
                for (v, ic, label) in entries {
                    let on = self.view == v || (matches!(self.view, View::Playlist(..)) && v == View::Playlists);
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 40.0), Sense::click());
                    if on || r.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(10), p.soft);
                    }
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(22.0, 22.0)), ic, p.text);
                    ui.painter().text(pos2(rect.left() + 52.0, rect.center().y), Align2::LEFT_CENTER, label, if on { bold(14.0) } else { FontId::proportional(14.0) }, p.text);
                    if r.clicked() {
                        self.go(v);
                    }
                }
                self.draw_now_playing(ui);
                if self.login != Login::Ok || self.channels.is_empty() {
                    return;
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(RichText::new(tr!("Abonnements")).font(bold(15.0)).color(p.text));
                ui.add_space(4.0);
                for c in self.channels.clone() {
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, 36.0), Sense::click());
                    let on = matches!(&self.view, View::Channel(id, _) if *id == c.id);
                    if on || r.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(10), p.soft);
                    }
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    self.avatar(ui, pos2(rect.left() + 24.0, rect.center().y), 12.0, &c.name, &c.avatar);
                    let g = crate::ui::galley(ui, &c.name, FontId::proportional(13.5), p.text, rect.width() - 56.0, 1);
                    ui.painter().galley(pos2(rect.left() + 52.0, rect.center().y - g.size().y / 2.0), g, p.text);
                    if r.clicked() {
                        self.open_channel(&c.id, &c.name, false);
                    } else if r.middle_clicked() {
                        self.open_channel(&c.id, &c.name, true);
                    }
                }
            });
        });
    }

    /// Rangée de catégories de l'accueil (celles que YouTube propose au compte).
    pub fn draw_chips(&mut self, ui: &mut Ui, key: &str) {
        let Some(f) = self.feeds.get(key).filter(|f| f.chips.len() > 1) else { return };
        let (chips, current) = (f.chips.clone(), f.chip);
        let p = self.pal;
        let mut chosen = None;
        Frame::new().inner_margin(Margin { left: 22, right: 22, top: 8, bottom: 6 }).show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("chips").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (i, c) in chips.iter().enumerate() {
                        if pill(ui, &p, &c.label, i == current).clicked() && i != current {
                            chosen = Some(i);
                        }
                    }
                });
            });
        });
        if let Some(i) = chosen {
            self.pick_chip(key, i);
        }
    }
}
