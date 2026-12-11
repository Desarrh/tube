//! Mise en page « Salon » : accueil en rayons de grandes affiches avec la vidéo survolée en grand,
//! page Recommandations (grille serrée), file d'attente réordonnable, fond flouté tiré de l'affiche
//! survolée, et le classement local qui nourrit tout cela.
use crate::api::{Item, Kind};
use crate::app::{App, Login, RankSig, View};
use crate::chrome::{bold, pill};
use crate::ui::{card_scale, galley, sub_text};
use egui::{Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use socle::icons::{self, Icon as Ic};
use socle::theme::fond::Calques;
use socle::tr;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Slot = Arc<Mutex<Option<(String, (u32, u32), bool, Calques)>>>;

/// Fond ambiant : le décor flouté de l'affiche survolée, préparé sur un thread.
#[derive(Default)]
pub struct Ambient {
    /// adresse de la miniature dont le fond est affiché
    url: String,
    size: (u32, u32),
    /// thème pour lequel le fond a été préparé
    dark: bool,
    want: String,
    since: Option<Instant>,
    busy: bool,
    busy_since: Option<Instant>,
    active: bool,
    slot: Slot,
}

/// Empreinte d'une liste (longueur, premier et dernier élément) : change quand le contenu change.
fn mix(v: &[Item]) -> usize {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.len().hash(&mut h);
    v.first().map(|i| &i.id).hash(&mut h);
    v.last().map(|i| &i.id).hash(&mut h);
    h.finish() as usize
}

const FEED_HOME: &str = "FEwhat_to_watch";
const FEED_SUBS: &str = "FEsubscriptions";

impl App {
    // ---------- Fond ambiant ----------

    /// Appelé à chaque image avec la miniature qui doit donner son décor (None : on garde le courant).
    pub fn ambient_tick(&mut self, ctx: &egui::Context, want: Option<String>) {
        let free = self.s.ambient && self.hab.fond_actif().source.est_uni();
        if !free {
            if self.amb.active {
                self.hab.imposer_calques(ctx, None);
                self.amb = Ambient::default();
            }
            return;
        }
        let ppp = ctx.pixels_per_point();
        let r = ctx.content_rect();
        let size = (((r.width() * ppp).round() as u32).max(16), ((r.height() * ppp).round() as u32).max(16));
        let ready = self.amb.slot.lock().ok().and_then(|mut s| s.take());
        if let Some((url, sz, dark, c)) = ready {
            self.amb.busy = false;
            self.hab.imposer_calques(ctx, Some(c));
            self.amb.url = url;
            self.amb.size = sz;
            self.amb.dark = dark;
            self.amb.active = true;
        }
        let Some(url) = want.filter(|u| !u.is_empty()) else { return };
        let dark = self.hab.sombre();
        // une préparation qui a échoué ne doit pas bloquer les suivantes
        if self.amb.busy && self.amb.busy_since.is_some_and(|t| t.elapsed() > Duration::from_secs(6)) {
            self.amb.busy = false;
        }
        if self.amb.busy || (url == self.amb.url && size == self.amb.size && dark == self.amb.dark) {
            return;
        }
        // on attend que le survol se stabilise (ou que la fenêtre cesse de changer de taille)
        if self.amb.want != url || self.amb.size != size && self.amb.since.is_none() {
            self.amb.want = url.clone();
            self.amb.since = Some(Instant::now());
        }
        let wait = if self.amb.active { Duration::from_millis(220) } else { Duration::ZERO };
        if let Some(t) = self.amb.since.filter(|t| t.elapsed() < wait) {
            ctx.request_repaint_after(wait - t.elapsed());
            return;
        }
        let _ = self.thumbs.get(&url, 0);
        let Some(bytes) = self.thumbs.encoded(&url) else { return };
        self.amb.busy = true;
        self.amb.busy_since = Some(Instant::now());
        self.amb.since = None;
        let (slot, teintes, ctx2) = (self.amb.slot.clone(), self.hab.teintes(), ctx.clone());
        std::thread::spawn(move || {
            let Ok(img) = image::load_from_memory(&bytes) else { return };
            // le centre de l'image : les bandes noires des miniatures 4:3 n'ont pas à teinter le fond
            let (iw, ih) = (img.width(), img.height());
            let img = if (iw as f32 / ih.max(1) as f32) < 1.5 { img.crop_imm(0, ih / 8, iw, ih * 3 / 4) } else { img };
            let img = img.thumbnail(320, 180).to_rgba8();
            let fond = socle::theme::fond::Fond { flou: 0.7, voile: 0.32, verre: 0.4, ..Default::default() };
            let c = socle::theme::fond::preparer(&img, size.0, size.1, &fond, teintes);
            if let Ok(mut s) = slot.lock() {
                *s = Some((url, size, dark, c));
            }
            ctx2.request_repaint();
        });
    }

    // ---------- Classement local ----------

    /// Contenu d'un flux, filtré et (si `rerank`) reclassé sur le PC. Gardé en mémoire tant que rien ne change.
    pub fn ranked_feed(&mut self, feed: &str, rerank: bool) -> Arc<Vec<Item>> {
        let len = self.feeds.get(feed).map_or(0, |f| mix(&f.items));
        let sig = self.rank_sig(len);
        let ck = format!("{feed}:{rerank}");
        if let Some((s, v)) = self.rank_cache.get(&ck) {
            if *s == sig {
                return v.clone();
            }
        }
        let items = self.feeds.get(feed).map(|f| f.items.clone()).unwrap_or_default();
        let out = Arc::new(self.rank_items(&items, rerank));
        self.rank_cache.insert(ck, (sig, out.clone()));
        out
    }

    fn rank_sig(&self, len: usize) -> RankSig {
        RankSig(self.reco.version * 2 + u64::from(self.reco.rerank), len, self.s.hide_shorts, self.s.hide_watched, self.channels.len(), self.s.positions.len())
    }

    pub fn rank_items(&mut self, items: &[Item], rerank: bool) -> Vec<Item> {
        let mut subs: HashSet<String> = self.channels.iter().map(|c| c.id.clone()).collect();
        subs.extend(self.channels.iter().map(|c| c.name.trim().to_lowercase()));
        let pos = &self.s.positions;
        let seen = |id: &str| pos.get(id).map(|p| (p.0 / p.1.max(1.0)) as f32).unwrap_or(0.0);
        let cx = crate::reco::Ctx { subs: &subs, seen: &seen, hide_shorts: self.s.hide_shorts, hide_seen: self.s.hide_watched };
        let ranked = self.reco.rank_with(items, &cx, rerank && self.reco.rerank);
        for r in &ranked {
            self.why.insert(r.item.id.clone(), r.why.clone());
        }
        ranked.into_iter().map(|r| r.item).collect()
    }

    /// Les propositions de la page Recommandations : accueil de YouTube, abonnements, et
    /// les suggestions liées à ce qu'on a regardé récemment.
    fn reco_items(&mut self) -> Arc<Vec<Item>> {
        let len = [FEED_HOME, FEED_SUBS].iter().map(|k| self.feeds.get(*k).map_or(0, |f| mix(&f.items))).fold(0usize, |a, b| a ^ b) ^ mix(&self.reco_pool);
        let sig = self.rank_sig(len);
        if let Some((s, v)) = self.rank_cache.get("reco") {
            if *s == sig {
                return v.clone();
            }
        }
        let mut all: Vec<Item> = Vec::new();
        for k in [FEED_HOME, FEED_SUBS] {
            if let Some(f) = self.feeds.get(k) {
                all.extend(f.items.iter().cloned());
            }
            if k == FEED_HOME {
                all.extend(self.reco_pool.iter().cloned());
            }
        }
        let out = Arc::new(self.rank_items(&all, true));
        self.rank_cache.insert("reco".into(), (sig, out.clone()));
        out
    }

    /// Demande les suggestions liées aux dernières vidéos regardées (une fois par quart d'heure).
    pub fn load_pool(&mut self) {
        if self.reco_pool_at.is_some_and(|t| t.elapsed() < Duration::from_secs(900)) {
            return;
        }
        self.reco_pool_at = Some(Instant::now());
        let mut recent: Vec<(u64, String)> = self.s.recent.iter().filter_map(|it| self.s.positions.get(&it.id).map(|p| (p.2, it.id.clone()))).collect();
        recent.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, id) in recent.into_iter().take(4) {
            let (api, tx, ctx) = (self.api.clone(), self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                if let Ok((p, _)) = api.related(&id) {
                    let _ = tx.send(crate::app::Msg::Pool(p.items));
                    ctx.request_repaint();
                }
            });
        }
    }

    pub fn pool_arrived(&mut self, items: Vec<Item>) {
        let have: HashSet<String> = self.reco_pool.iter().map(|i| i.id.clone()).collect();
        self.reco_pool.extend(items.into_iter().filter(|i| i.kind == Kind::Video && !have.contains(&i.id)));
        self.reco_pool.truncate(300);
    }

    /// « Pas intéressé » sur une vidéo : elle disparaît tout de suite (et YouTube est prévenu s'il le permet).
    /// Refait le filtrage des suggestions de la vidéo en cours (après un « pas intéressé »).
    pub fn refilter_related(&mut self) {
        let Some(items) = self.watch.as_ref().map(|w| w.related.clone()) else { return };
        let r = self.rank_items(&items, true);
        if let Some(w) = self.watch.as_mut() {
            w.related = r;
        }
    }

    pub fn dismiss(&mut self, it: &Item) {
        self.reco.hide_video(&it.id);
        self.refilter_related();
        if !it.not_interested.is_empty() {
            self.not_interested(it, false);
        } else {
            self.toast(tr!("Vidéo masquée"));
        }
    }

    pub fn dismiss_channel(&mut self, it: &Item) {
        self.reco.hide_channel(it);
        self.refilter_related();
        if !it.no_channel.is_empty() {
            self.not_interested(it, true);
        } else {
            self.toast(tr!("Chaîne masquée : {c}", c = it.channel));
        }
    }

    // ---------- Petits boutons au survol ----------

    /// En haut à gauche d'une vignette survolée : ajouter à la file, pas intéressé.
    pub fn quick_buttons(&mut self, ui: &mut Ui, th: Rect, it: &Item) {
        if it.kind != Kind::Video {
            return;
        }
        let tips = [(Ic::Plus, tr!("Ajouter à la file d'attente")), (Ic::Close, tr!("Pas intéressé (clic droit : la chaîne ou le sujet)"))];
        for (k, (ic, tip)) in tips.into_iter().enumerate() {
            let r = Rect::from_center_size(th.left_top() + vec2(22.0 + k as f32 * 32.0, 22.0), vec2(28.0, 28.0));
            let resp = ui.interact(r, Id::new(("qb", k, &it.id)), Sense::click());
            let a = if resp.hovered() { 235 } else { 175 };
            ui.painter().circle_filled(r.center(), 14.0, Color32::from_black_alpha(a));
            icons::paint(ui.painter(), r.shrink(7.0), ic, Color32::WHITE);
            let resp = resp.on_hover_text(tip);
            if resp.clicked() {
                if k == 0 {
                    self.enqueue(it, false);
                } else {
                    self.dismiss(it);
                }
            }
        }
    }

    // ---------- Accueil ----------

    pub fn draw_home(&mut self, ui: &mut Ui) {
        let p = self.pal;
        if self.feeds.get(FEED_HOME).is_none() {
            self.load_feed(&View::Home, false);
        }
        if self.login == Login::Ok && !self.feeds.contains_key(FEED_SUBS) {
            self.load_feed(&View::Subs, false);
        }
        self.thumbs_missing = 0;
        let for_you = self.ranked_feed(FEED_HOME, true);
        let subs = if self.login == Login::Ok { self.ranked_feed(FEED_SUBS, false) } else { Arc::new(Vec::new()) };
        let loading = self.feeds.get(FEED_HOME).is_some_and(|f| f.loading);
        let error = self.feeds.get(FEED_HOME).and_then(|f| f.error.clone());
        let mut again: Vec<Item> = self
            .s
            .recent
            .iter()
            .filter(|it| self.s.positions.get(&it.id).is_some_and(|x| x.0 / x.1.max(1.0) < 0.95))
            .cloned()
            .collect();
        again.sort_by_key(|it| std::cmp::Reverse(self.s.positions.get(&it.id).map_or(0, |x| x.2)));
        again.truncate(16);
        let queue: Vec<Item> = self.s.file.iter().take(16).cloned().collect();
        if self.focus.is_none() {
            self.focus = for_you.first().cloned();
        }
        let full = ui.available_rect_before_wrap();
        let k = (full.width() / 1380.0).clamp(0.72, 1.3);
        let left = full.left() + 22.0;
        let width = full.width() - 44.0;
        let mut hovered = false;
        egui::ScrollArea::vertical().id_salt("salon").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_width(full.width());
            // la vidéo mise en avant : la dernière survolée
            let (hero, _) = ui.allocate_exact_size(vec2(full.width(), 246.0 * k), Sense::hover());
            if let Some(it) = self.focus.clone() {
                self.draw_hero(ui, Rect::from_min_size(pos2(left, hero.top() + 6.0), vec2(width.min(900.0), hero.height() - 6.0)), &it, k);
            } else if loading {
                ui.put(Rect::from_center_size(hero.center(), vec2(30.0, 30.0)), egui::Spinner::new());
            }
            if let Some(e) = &error {
                ui.label(RichText::new(tr!("Erreur : {e}", e = e)).color(p.del));
                if ui.button(tr!("Réessayer")).clicked() {
                    self.load_feed(&View::Home, false);
                }
            }
            if !queue.is_empty() {
                hovered |= self.rail(ui, "file", tr!("File d'attente"), &queue, left, width, k, true);
            }
            if !for_you.is_empty() {
                hovered |= self.rail(ui, "toi", tr!("Pour toi"), &for_you[..for_you.len().min(24)], left, width, k, true);
            } else if loading {
                ui.add_space(30.0);
                ui.horizontal(|ui| {
                    ui.add_space(left - full.left());
                    ui.add(egui::Spinner::new());
                });
            }
            if !again.is_empty() {
                hovered |= self.rail(ui, "reprendre", tr!("Reprendre"), &again, left, width, k, false);
            }
            if !subs.is_empty() {
                hovered |= self.rail(ui, "abos", tr!("Dans tes abonnements"), &subs[..subs.len().min(24)], left, width, k, false);
            }
            if for_you.len() > 24 {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(left - full.left());
                    if pill(ui, &p, tr!("Voir toutes les recommandations"), true).clicked() {
                        self.go(View::Reco);
                    }
                });
            }
            ui.add_space(40.0);
        });
        let _ = hovered;
    }

    /// Adresse de la miniature affichée (DeArrow compris) : c'est elle qui teinte le fond.
    pub fn thumb_url(&mut self, it: &Item) -> String {
        let (_, alt, _) = self.shown(&it.id, &it.title);
        alt.unwrap_or_else(|| it.thumb.clone())
    }

    fn draw_hero(&mut self, ui: &mut Ui, area: Rect, it: &Item, k: f32) {
        let p = self.pal;
        let (title, _, branded) = self.shown(&it.id, &it.title);
        let mut y = area.top() + 4.0;
        if !it.channel.is_empty() {
            self.avatar(ui, pos2(area.left() + 14.0, y + 14.0), 14.0, &it.channel, &it.avatar);
            let r = ui.painter().text(pos2(area.left() + 38.0, y + 14.0), Align2::LEFT_CENTER, &it.channel, bold(15.0), p.text);
            if !it.meta.is_empty() {
                let g = galley(ui, &it.meta, FontId::proportional(14.0), p.text.gamma_multiply(0.75), 420.0, 1);
                ui.painter().galley(pos2(r.right() + 12.0, y + 14.0 - g.size().y / 2.0), g, p.text);
            }
        }
        y += 38.0;
        let g = galley(ui, &title, bold(38.0 * k), p.text, area.width(), 2);
        let h = g.size().y;
        ui.painter().galley(pos2(area.left() - 1.0, y), g, p.text);
        if branded {
            self.original_button(ui, pos2(area.left() + 14.0, y + h + 22.0), &it.id);
        }
        y += h + 14.0;
        let mut x = area.left() + if branded { 34.0 } else { 0.0 };
        if !it.duration.is_empty() {
            let r = ui.painter().text(pos2(x, y + 20.0), Align2::LEFT_CENTER, &it.duration, bold(15.0), p.text.gamma_multiply(0.9));
            x = r.right() + 20.0;
        }
        let mk = |ui: &mut Ui, x: f32, label: &str, ic: Ic, strong: bool, id: &str| -> egui::Response {
            let w = 46.0 + label.chars().count() as f32 * 9.5;
            let r = Rect::from_min_size(pos2(x, y), vec2(w, 40.0));
            let resp = ui.interact(r, Id::new(id), Sense::click());
            let fill = if strong { p.text } else { p.popup.gamma_multiply(if resp.hovered() { 1.0 } else { 0.8 }) };
            ui.painter().rect_filled(r, CornerRadius::same(20), if strong && resp.hovered() { p.text.gamma_multiply(0.88) } else { fill });
            let fg = if strong { p.popup } else { p.text };
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(18.0, 18.0)), ic, fg);
            ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, label, bold(15.0), fg);
            resp
        };
        let play = mk(ui, x, tr!("Lire"), Ic::Play, true, "hero_play");
        if play.clicked() {
            self.open(it, None);
        }
        let next = mk(ui, x + 140.0, tr!("Ensuite"), Ic::Next, false, "hero_next");
        if next.clicked() {
            self.enqueue(it, true);
        }
        if self.login == Login::Ok {
            let later = Rect::from_min_size(pos2(x + 140.0 + 150.0, y), vec2(40.0, 40.0));
            let resp = ui.interact(later, Id::new("hero_later"), Sense::click());
            ui.painter().circle_filled(later.center(), 20.0, p.popup.gamma_multiply(if resp.hovered() { 1.0 } else { 0.8 }));
            icons::paint(ui.painter(), later.shrink(11.0), Ic::Clock, p.text);
            if resp.on_hover_text(tr!("Enregistrer dans « À regarder plus tard »")).clicked() {
                self.add_watch_later(it);
            }
        }
        if let Some(why) = self.why.get(&it.id) {
            ui.painter().text(pos2(area.left(), y + 58.0), Align2::LEFT_TOP, why, FontId::proportional(13.0), p.text.gamma_multiply(0.7));
        }
    }

    /// Un rayon : titre et rangée d'affiches qui défile à l'horizontale (molette+Maj, glisser, flèches).
    #[allow(clippy::too_many_arguments)]
    fn rail(&mut self, ui: &mut Ui, id: &str, title: &str, items: &[Item], left: f32, width: f32, k: f32, big: bool) -> bool {
        let p = self.pal;
        let (w, h) = if big { (288.0 * k, 162.0 * k) } else { (214.0 * k, 120.0 * k) };
        let gap = 20.0 * k;
        ui.add_space(10.0);
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        ui.painter().text(pos2(left, head.center().y), Align2::LEFT_CENTER, title, bold(19.0), p.text);
        let row_h = h + 62.0;
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
        let total = items.len() as f32 * (w + gap) + 20.0;
        let sid = Id::new(("rail", id));
        let target: Option<f32> = ui.ctx().data_mut(|d| d.remove_temp(sid));
        let mut hovered = false;
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(row.left(), row.top()), row.max)));
        let mut sa = egui::ScrollArea::horizontal().id_salt(sid).auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if let Some(t) = target {
            sa = sa.horizontal_scroll_offset(t);
        }
        let out = sa.show(&mut cui, |ui| {
            let (content, _) = ui.allocate_exact_size(vec2(total + left - row.left(), row_h), Sense::hover());
            for (i, it) in items.iter().enumerate() {
                let th = Rect::from_min_size(pos2(content.left() + left - row.left() + i as f32 * (w + gap), content.top() + 6.0), vec2(w, h));
                if !ui.is_rect_visible(th.expand2(vec2(10.0, 60.0))) {
                    continue;
                }
                hovered |= self.poster(ui, th, it, items, i, if big { 14.0 } else { 12.5 });
            }
        });
        let _ = width;
        // flèches sur les bords, quand la souris est sur le rayon
        if resp.hovered() || ui.rect_contains_pointer(row) {
            let off = out.state.offset().x;
            let max = (out.content_size.x - out.inner_rect.width()).max(0.0);
            for (dir, x) in [(-1.0f32, row.left() + 14.0), (1.0, row.right() - 14.0)] {
                if (dir < 0.0 && off < 2.0) || (dir > 0.0 && off > max - 2.0) {
                    continue;
                }
                let r = Rect::from_center_size(pos2(x, row.top() + 6.0 + h / 2.0), vec2(36.0, 36.0));
                let b = ui.interact(r, Id::new(("rail_btn", id, dir as i32)), Sense::click());
                ui.painter().circle_filled(r.center(), 18.0, Color32::from_black_alpha(if b.hovered() { 230 } else { 170 }));
                icons::paint(ui.painter(), r.shrink(9.0), if dir < 0.0 { Ic::ChevronLeft } else { Ic::ChevronRight }, Color32::WHITE);
                if b.clicked() {
                    let t = (off + dir * row.width() * 0.8).clamp(0.0, max);
                    ui.ctx().data_mut(|d| d.insert_temp(sid, t));
                    ui.ctx().request_repaint();
                }
            }
        }
        hovered
    }

    /// Une affiche : miniature (DeArrow), durée, reprise, titre et chaîne dessous. Renvoie vrai si survolée.
    fn poster(&mut self, ui: &mut Ui, th: Rect, it: &Item, list: &[Item], idx: usize, tsize: f32) -> bool {
        let p = self.pal;
        let full = Rect::from_min_max(th.min, pos2(th.right(), th.bottom() + 56.0));
        let r = ui.interact(full, Id::new(("poster", &it.id, idx)), Sense::click());
        let hot = ui.rect_contains_pointer(full);
        if hot {
            if self.focus.as_ref().is_none_or(|f| f.id != it.id) {
                self.focus = Some(it.clone());
            }
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let (title, alt, branded) = self.shown(&it.id, &it.title);
        let url = self.thumb_choice(ui, th.width(), &it.thumb, alt);
        let th = self.paint_thumb(ui, th, &url, Some(p.bg));
        let focus = self.focus.as_ref().is_some_and(|f| f.id == it.id);
        if hot || focus {
            ui.painter().rect_stroke(th.expand(2.0), CornerRadius::same(14), Stroke::new(if hot { 3.0 } else { 2.0 }, if hot { p.text } else { p.text.gamma_multiply(0.5) }), egui::StrokeKind::Outside);
        }
        if !it.duration.is_empty() && it.kind == Kind::Video {
            let g = galley(ui, &it.duration, bold(12.0), Color32::WHITE, 120.0, 1);
            let b = Rect::from_min_size(pos2(th.right() - g.size().x - 16.0, th.bottom() - g.size().y - 12.0), g.size() + vec2(10.0, 4.0));
            ui.painter().rect_filled(b, CornerRadius::same(5), if it.live { crate::chrome::RED } else { Color32::from_black_alpha(215) });
            ui.painter().galley(b.min + vec2(5.0, 2.0), g, Color32::WHITE);
        }
        let prog = self.s.positions.get(&it.id).map(|x| (x.0 / x.1.max(1.0)) as f32).unwrap_or(it.progress);
        if prog > 0.0 {
            let bar = Rect::from_min_size(pos2(th.left() + 8.0, th.bottom() - 5.0), vec2(th.width() - 16.0, 4.0));
            ui.painter().rect_filled(bar, CornerRadius::same(2), Color32::from_white_alpha(90));
            ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * prog.min(1.0), 4.0)), CornerRadius::same(2), crate::chrome::RED);
        }
        if hot {
            self.quick_buttons(ui, th, it);
            if branded {
                self.original_button(ui, th.right_top() + vec2(-20.0, 20.0), &it.id);
            }
            self.hovering(Some(&it.id));
        }
        let g = galley(ui, &title, bold(tsize), p.text, th.width(), 1);
        let h = g.size().y;
        ui.painter().galley(pos2(th.left(), th.bottom() + 10.0), g, p.text);
        let sub = if it.meta.is_empty() { it.channel.clone() } else if it.channel.is_empty() { it.meta.clone() } else { format!("{} · {}", it.channel, it.meta) };
        let g = galley(ui, &sub, FontId::proportional(tsize - 1.5), sub_text(&p), th.width(), 1);
        ui.painter().galley(pos2(th.left(), th.bottom() + 12.0 + h), g, sub_text(&p));
        if let Some(why) = self.why.get(&it.id).filter(|_| hot) {
            r.clone().on_hover_text(why);
        }
        r.context_menu(|ui| self.item_menu(ui, it, Some((list, idx))));
        if r.middle_clicked() {
            self.open_in_tab(it);
        }
        if r.clicked() {
            if self.s.file.iter().any(|x| x.id == it.id) {
                let i = self.s.file.iter().position(|x| x.id == it.id).unwrap_or(0);
                self.play_file(i);
            } else {
                self.open(it, Some((list.to_vec(), idx)));
            }
        }
        hot
    }

    // ---------- Recommandations : grille serrée ----------

    pub fn draw_reco(&mut self, ui: &mut Ui) {
        let p = self.pal;
        if !self.feeds.contains_key(FEED_HOME) {
            self.load_feed(&View::Home, false);
        }
        if self.login == Login::Ok && !self.feeds.contains_key(FEED_SUBS) {
            self.load_feed(&View::Subs, false);
        }
        self.load_pool();
        self.thumbs_missing = 0;
        let items = self.reco_items();
        let loading = self.feeds.get(FEED_HOME).is_some_and(|f| f.loading);
        let has_more = self.feeds.get(FEED_HOME).is_some_and(|f| f.cont.is_some());
        Frame::new().inner_margin(Margin { left: 22, right: 22, top: 4, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Recommandations")).font(bold(22.0)));
                if loading {
                    ui.add(egui::Spinner::new().size(16.0));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut on = self.reco.rerank;
                    if ui.checkbox(&mut on, RichText::new(tr!("Classées sur ce PC d'après ce que tu regardes")).size(13.0).color(p.muted)).changed() {
                        self.reco.rerank = on;
                        self.reco.touch_pub();
                    }
                });
            });
        });
        if items.is_empty() {
            Frame::new().inner_margin(Margin::symmetric(22, 10)).show(ui, |ui| {
                ui.label(RichText::new(if loading { tr!("Chargement…") } else { tr!("Rien à proposer pour l'instant.") }).color(p.muted));
            });
            return;
        }
        let gap = 16.0;
        let avail = ui.available_width() - 44.0;
        let cols = ((avail + gap) / (285.0 + gap)).round().clamp(3.0, 6.0) as usize;
        let cw = (avail - gap * (cols - 1) as f32) / cols as f32;
        let ch = cw * 9.0 / 16.0 + 92.0 * card_scale(cw);
        let rows = items.len().div_ceil(cols);
        let mut need_more = false;
        egui::ScrollArea::vertical().id_salt("reco").auto_shrink([false, false]).show_rows(ui, ch + gap, rows + 1, |ui, range| {
            for row in range {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ch + gap), Sense::hover());
                if row >= rows {
                    if has_more || loading {
                        need_more |= has_more;
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr!("Chargement de la suite…"), FontId::proportional(13.0), p.muted);
                    }
                    continue;
                }
                if row + 2 >= rows {
                    need_more |= has_more;
                }
                for c in 0..cols {
                    let i = row * cols + c;
                    let Some(it) = items.get(i) else { break };
                    let r = Rect::from_min_size(pos2(rect.left() + 22.0 + c as f32 * (cw + gap), rect.top()), vec2(cw, ch));
                    self.card(ui, r, it, i, &items);
                }
            }
        });
        if need_more && !loading && self.feeds.get(FEED_HOME).is_some_and(|f| f.error.is_none()) {
            self.load_feed(&View::Home, true);
        }
    }

    // ---------- File d'attente ----------

    pub fn draw_queue(&mut self, ui: &mut Ui) {
        let p = self.pal;
        self.thumbs_missing = 0;
        let file = self.s.file.clone();
        let playing = self.watch.as_ref().map(|w| w.item.clone());
        let mut act: Option<(usize, u8)> = None;
        let mut play_all = false;
        let mut clear = false;
        Frame::new().inner_margin(Margin { left: 22, right: 22, top: 4, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("File d'attente")).font(bold(22.0)));
                ui.label(RichText::new(tr!("{n} vidéo|{n} vidéos", n = file.len())).color(p.muted));
                ui.add_space(12.0);
                if !file.is_empty() && pill(ui, &p, tr!("Tout lire"), true).clicked() {
                    play_all = true;
                }
                if !file.is_empty() && pill(ui, &p, tr!("Vider"), false).clicked() {
                    clear = true;
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new(tr!("Clic droit sur une vidéo, ou le bouton +, pour l'ajouter ici. Glisse les lignes pour changer l'ordre.")).size(13.0).color(p.muted));
        });
        let w = ui.available_width() - 44.0;
        let row_h = 84.0;
        let mut dropped: Option<usize> = None;
        let mut drop: Option<(usize, usize)> = None;
        egui::ScrollArea::vertical().id_salt("queue").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            if let Some(it) = &playing {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                ui.painter().text(pos2(rect.left() + 22.0, rect.center().y), Align2::LEFT_CENTER, tr!("En lecture : {t}", t = it.title), FontId::proportional(13.5), p.muted);
            }
            if file.is_empty() {
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.label(RichText::new(tr!("La file est vide.")).size(16.0));
                });
            }
            let mut rects: Vec<Rect> = Vec::new();
            for (i, it) in file.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click_and_drag());
                let row = Rect::from_min_size(pos2(rect.left() + 22.0, rect.top()), vec2(w, row_h - 6.0));
                rects.push(rect);
                let dragging = resp.dragged();
                if resp.hovered() || dragging {
                    ui.painter().rect_filled(row, CornerRadius::same(10), if dragging { p.sel_bg } else { p.hover_bg });
                    ui.ctx().set_cursor_icon(if dragging { CursorIcon::Grabbing } else { CursorIcon::Grab });
                }
                ui.painter().text(pos2(row.left() + 20.0, row.center().y), Align2::CENTER_CENTER, (i + 1).to_string(), bold(15.0), p.muted);
                let th = Rect::from_min_size(row.min + vec2(42.0, 4.0), vec2(120.0, 68.0));
                let (title, alt, _) = self.shown(&it.id, &it.title);
                let url = self.thumb_choice(ui, th.width(), &it.thumb, alt);
                let th = self.paint_thumb(ui, th, &url, Some(if dragging { p.sel_bg } else { p.bg }));
                if !it.duration.is_empty() {
                    let g = galley(ui, &it.duration, FontId::proportional(11.0), Color32::WHITE, 100.0, 1);
                    let b = Rect::from_min_size(pos2(th.right() - g.size().x - 10.0, th.bottom() - g.size().y - 8.0), g.size() + vec2(6.0, 3.0));
                    ui.painter().rect_filled(b, CornerRadius::same(3), Color32::from_black_alpha(200));
                    ui.painter().galley(b.min + vec2(3.0, 1.5), g, Color32::WHITE);
                }
                let tx = th.right() + 14.0;
                let tw = (row.right() - 190.0 - tx).max(80.0);
                let g = galley(ui, &title, bold(15.0), p.text, tw, 2);
                let h = g.size().y;
                ui.painter().galley(pos2(tx, row.top() + 8.0), g, p.text);
                let g = galley(ui, &it.channel, FontId::proportional(13.0), sub_text(&p), tw, 1);
                ui.painter().galley(pos2(tx, row.top() + 12.0 + h), g, sub_text(&p));
                // boutons : lire maintenant, monter, descendre, retirer
                let mut bx = row.right() - 22.0;
                for (code, ic, tip) in [(3u8, Ic::Close, tr!("Retirer de la file")), (2, Ic::ChevronDown, tr!("Descendre")), (1, Ic::ChevronUp, tr!("Monter")), (0, Ic::Play, tr!("Lire maintenant"))] {
                    let b = Rect::from_center_size(pos2(bx, row.center().y), vec2(34.0, 34.0));
                    bx -= 40.0;
                    let enabled = !(code == 1 && i == 0 || code == 2 && i + 1 == file.len());
                    let br = ui.interact(b, Id::new(("q_btn", code, &it.id)), if enabled { Sense::click() } else { Sense::hover() });
                    if enabled && br.hovered() {
                        ui.painter().circle_filled(b.center(), 17.0, p.popup);
                    }
                    icons::paint(ui.painter(), b.shrink(8.0), ic, if enabled { p.text } else { p.muted.gamma_multiply(0.4) });
                    if br.on_hover_text(tip).clicked() {
                        act = Some((i, code));
                    }
                }
                if resp.drag_stopped() {
                    dropped = Some(i);
                } else if dragging {
                    if let Some(pt) = ui.ctx().pointer_latest_pos() {
                        let y = pt.y.clamp(ui.clip_rect().top(), ui.clip_rect().bottom());
                        ui.painter().hline(row.left()..=row.right(), y, Stroke::new(2.5, p.accent));
                    }
                }
                if resp.clicked() {
                    act = Some((i, 0));
                }
                resp.context_menu(|ui| {
                    if ui.button(tr!("Lire maintenant")).clicked() {
                        act = Some((i, 0));
                        ui.close();
                    }
                    if ui.button(tr!("Retirer de la file")).clicked() {
                        act = Some((i, 3));
                        ui.close();
                    }
                });
            }
            if let (Some(i), Some(pt)) = (dropped, ui.ctx().pointer_latest_pos()) {
                let to = rects.iter().position(|r| pt.y < r.bottom()).unwrap_or(file.len() - 1);
                if to != i {
                    drop = Some((i, to));
                }
            }
            ui.add_space(40.0);
        });
        // actions : après le dessin (la file ne change pas pendant qu'on la parcourt)
        if let Some((from, to)) = drop {
            let it = self.s.file.remove(from);
            self.s.file.insert(to.min(self.s.file.len()), it);
        }
        match act {
            Some((i, 0)) => self.play_file(i),
            Some((i, 1)) if i > 0 => self.s.file.swap(i, i - 1),
            Some((i, 2)) if i + 1 < self.s.file.len() => self.s.file.swap(i, i + 1),
            Some((i, 3)) if i < self.s.file.len() => {
                self.s.file.remove(i);
            }
            _ => {}
        }
        if play_all {
            self.play_file(0);
        }
        if clear {
            self.s.file.clear();
        }
    }
}

