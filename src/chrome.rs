//! Habillage proche de YouTube : couleurs, barre du haut, barre latérale (avec les chaînes
//! suivies), catégories de l'accueil, avatars et boutons en pastille.
use crate::app::{App, Login, View};
use egui::{Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use socle::icons::{self, Icon as Ic};
use socle::theme::{Palette, hex};
use socle::tr;

pub const RED: Color32 = Color32::from_rgb(0xFF, 0x00, 0x33);

pub fn bold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// Bouton en pastille. `strong` : fond clair sur sombre (S'abonner, catégorie choisie).
pub fn pill(ui: &mut Ui, p: &Palette, text: &str, strong: bool) -> egui::Response {
    let t = RichText::new(text).font(bold(13.5)).color(if strong { p.popup } else { p.text });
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

    /// Barre du haut, transparente : retour à gauche, recherche au centre (quand on la demande),
    /// actualiser, aide, réglages et compte à droite.
    pub fn draw_top(&mut self, ui: &mut Ui) {
        let p = self.pal;
        if self.focus_search {
            self.search_open = true;
        }
        egui::Panel::top("top").show_separator_line(false).frame(Frame::new().inner_margin(Margin::symmetric(16, 8))).show(ui, |ui| {
            let full = ui.available_width();
            let (bar, _) = ui.allocate_exact_size(vec2(full, 40.0), Sense::hover());
            let cy = bar.center().y;
            let button = |ui: &mut Ui, x: f32, id: &str, ic: Ic, tip: &str, enabled: bool| {
                let r = Rect::from_center_size(pos2(x, cy), vec2(38.0, 38.0));
                let resp = ui.interact(r, Id::new(id), if enabled { Sense::click() } else { Sense::hover() });
                if enabled && resp.hovered() {
                    ui.painter().circle_filled(r.center(), 19.0, p.hover_bg);
                }
                icons::paint(ui.painter(), r.shrink(8.0), ic, if enabled { p.text } else { p.muted.gamma_multiply(0.4) });
                resp.on_hover_text(tip)
            };
            if button(ui, bar.left() + 19.0, "t_back", Ic::Back, tr!("Retour (Alt+← ou bouton arrière de la souris)"), !self.back.is_empty()).clicked() {
                self.go_back();
            }
            let mut x = bar.right() - 19.0;
            let (dot, tip) = match self.login {
                Login::Ok => (p.add, tr!("● connecté")),
                Login::Skipped => (p.muted, tr!("○ sans compte")),
                _ => (p.live, tr!("○ non connecté")),
            };
            let me = Rect::from_center_size(pos2(x, cy), vec2(34.0, 34.0));
            let mr = ui.interact(me, Id::new("t_me"), Sense::click());
            ui.painter().circle_filled(me.center(), 16.0, p.popup);
            ui.painter().circle_filled(me.center(), 5.0, dot);
            if mr.on_hover_text(tip).clicked() {
                self.go(View::Settings);
            }
            x -= 46.0;
            if button(ui, x, "t_set", Ic::Settings, tr!("Réglages"), true).clicked() {
                self.go(View::Settings);
            }
            x -= 42.0;
            if button(ui, x, "t_help", Ic::Help, tr!("Raccourcis (F1)"), true).clicked() {
                self.help = true;
            }
            x -= 42.0;
            if button(ui, x, "t_refresh", Ic::Refresh, tr!("Actualiser (F5)"), true).clicked() {
                self.refresh();
            }
            if self.search_open || matches!(self.view, View::Search(_)) {
                let w = (x - bar.left() - 120.0).clamp(160.0, 640.0);
                let sx = (bar.center().x - w / 2.0).max(bar.left() + 60.0);
                let area = Rect::from_min_size(pos2(sx, bar.top() + 3.0), vec2(w, 34.0));
                let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)));
                self.draw_search(&mut sui, w);
                // la recherche se referme quand on la quitte sans rien taper
                let focused = ui.memory(|m| m.has_focus(Id::new("search")));
                if !focused && self.search.is_empty() && !matches!(self.view, View::Search(_)) && !self.focus_search {
                    self.search_open = false;
                }
            }
        });
    }

    /// Barre des onglets : affichée seulement quand il y en a plusieurs.
    pub fn show_tabs(&self) -> bool {
        self.tabs.len() > 1
    }

    /// Dock d'icônes à gauche, en verre : recherche, accueil, recommandations, abonnements,
    /// file d'attente, plus tard, historique, playlists.
    pub fn draw_dock(&mut self, ui: &mut Ui) {
        let p = self.pal;
        egui::Panel::left("dock").show_separator_line(false).resizable(false).exact_size(92.0).frame(Frame::new()).show(ui, |ui| {
            let full = ui.max_rect();
            let q = self.s.file.len();
            let mut entries: Vec<(Option<View>, Ic, String)> = vec![
                (None, Ic::Search, tr!("Rechercher (Ctrl+F)").into()),
                (Some(View::Home), Ic::Home, tr!("Accueil").into()),
                (Some(View::Reco), Ic::Grid, tr!("Recommandations").into()),
                (Some(View::Subs), Ic::ListView, tr!("Abonnements").into()),
                (Some(View::Queue), Ic::Playlist, if q > 0 { tr!("File d'attente · {n}", n = q) } else { tr!("File d'attente").into() }),
                (Some(View::Later), Ic::Clock, tr!("À regarder plus tard").into()),
                (Some(View::History), Ic::History, tr!("Historique").into()),
                (Some(View::Playlists), Ic::Folder, tr!("Playlists").into()),
            ];
            if let Some(w) = &self.watch {
                entries.push((Some(View::Watch), Ic::Play, tr!("En lecture : {t}", t = w.item.title)));
            }
            let (h, gap) = (44.0, 8.0);
            let total = entries.len() as f32 * (h + gap) + 16.0;
            let r = Rect::from_min_size(pos2(full.left() + 14.0, (full.center().y - total / 2.0).max(full.top() + 4.0)), vec2(h + 16.0, total));
            self.hab.marquer(ui.ctx(), r, 16.0);
            if !self.hab.avec_image() {
                ui.painter().rect_filled(r, CornerRadius::same(16), self.hab.palette_base().surface);
            }
            let line = if self.hab.avec_image() { Color32::WHITE.gamma_multiply(if p.dark { 0.14 } else { 0.7 }) } else { p.border };
            ui.painter().rect_stroke(r, CornerRadius::same(16), Stroke::new(1.0, line), egui::StrokeKind::Inside);
            let mut y = r.top() + 10.0;
            for (i, (view, ic, tip)) in entries.into_iter().enumerate() {
                let b = Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(h, h));
                let on = view.as_ref().is_some_and(|v| self.view == *v || (matches!(self.view, View::Playlist(..)) && *v == View::Playlists));
                let resp = ui.interact(b, Id::new(("dock", i)), Sense::click());
                if on || resp.hovered() {
                    ui.painter().circle_filled(b.center(), h / 2.0, if on { p.sel_bg } else { p.hover_bg });
                }
                icons::paint(ui.painter(), b.shrink(11.0), ic, p.text);
                if view == Some(View::Queue) && q > 0 {
                    let c = b.right_top() + vec2(-8.0, 9.0);
                    ui.painter().circle_filled(c, 8.0, p.accent);
                    ui.painter().text(c, Align2::CENTER_CENTER, q.min(99).to_string(), FontId::proportional(10.5), p.on_accent);
                }
                if resp.on_hover_text(tip).clicked() {
                    match view {
                        None => {
                            self.search_open = true;
                            self.focus_search = true;
                        }
                        Some(v) => {
                            if self.view == v {
                                self.scroll_to_top = true;
                            }
                            self.go(v);
                        }
                    }
                }
                y += h + gap;
                if i == 0 {
                    ui.painter().hline(r.left() + 14.0..=r.right() - 14.0, y - gap / 2.0, Stroke::new(1.0, p.border));
                }
            }
        });
    }
}
