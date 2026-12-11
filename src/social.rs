//! J'aime / je n'aime pas, abonnement et commentaires, avec la session du compte (InnerTube,
//! comme le site). Les écritures ne partent jamais vers YouTube en mode test (voir `Api::post`).
use crate::api::{Api, find};
use crate::app::{App, Login, Msg};
use crate::chrome::{bold, pill};
use egui::{CornerRadius, Frame, Margin, RichText, Sense, Ui, vec2};
use serde_json::{Value, json};
use socle::tr;

/// État de la vidéo vis-à-vis du compte, lu dans la réponse « next » (la même que les suggestions).
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Social {
    /// 1 = J'aime, -1 = Je n'aime pas, 0 = rien
    pub like: i8,
    pub like_count: String,
    pub channel_id: String,
    pub subscribed: bool,
    /// « 1,2 M d'abonnés », déjà dans la bonne langue
    pub subscribers: String,
    pub avatar: String,
    comments_token: Option<String>,
}

#[derive(Default, Clone, Debug)]
pub struct Comment {
    pub author: String,
    pub text: String,
    pub when: String,
    pub likes: String,
    pub replies: String,
}

#[derive(Default, Clone, Debug)]
pub struct Comments {
    pub list: Vec<Comment>,
    /// jeton de la page suivante
    pub next: Option<String>,
    /// « 12 345 commentaires », déjà dans la langue demandée à YouTube
    pub title: String,
    /// jeton d'écriture (présent seulement avec un compte)
    pub create: Option<String>,
}

#[derive(Default)]
pub struct State {
    pub info: Option<Social>,
    pub comments: Comments,
    asked: bool,
    loading: bool,
    error: Option<String>,
    pub draft: String,
    posting: bool,
}

/// Écriture envoyée au compte ; en cas d'échec, l'affichage revient à l'état d'avant.
#[derive(Debug)]
pub enum Action {
    Rate { before: i8 },
    Subscribe { before: bool },
    Comment { text: String },
}

pub fn parse_social(v: &Value) -> Social {
    let status = find(v, "likeStatusEntity").and_then(|e| e["likeStatus"].as_str()).unwrap_or("");
    let button = find(v, "subscribeButtonRenderer");
    let subscribed = find(v, "subscriptionStateEntity").and_then(|e| e["subscribed"].as_bool()).or_else(|| button.and_then(|b| b["subscribed"].as_bool()));
    Social {
        like: match status {
            "LIKE" => 1,
            "DISLIKE" => -1,
            _ => 0,
        },
        like_count: find(v, "segmentedLikeDislikeButtonViewModel").and_then(|s| find(s, "likeButtonViewModel")).and_then(|s| find(s, "defaultButtonViewModel")).and_then(|b| b["buttonViewModel"]["title"].as_str()).unwrap_or("").to_string(),
        channel_id: button.and_then(|b| b["channelId"].as_str()).or_else(|| find(v, "videoOwnerRenderer").and_then(|o| find(o, "browseId")).and_then(|i| i.as_str())).unwrap_or("").to_string(),
        subscribed: subscribed.unwrap_or(false),
        subscribers: find(v, "videoOwnerRenderer").and_then(|o| o["subscriberCountText"]["simpleText"].as_str()).unwrap_or("").to_string(),
        avatar: find(v, "videoOwnerRenderer").map(|o| crate::api::avatar_url(&o["thumbnail"])).unwrap_or_default(),
        comments_token: comment_section(v).and_then(|s| find(s, "token")).and_then(|t| t.as_str()).map(str::to_string),
    }
}

fn comment_section(v: &Value) -> Option<&Value> {
    match v {
        Value::Object(m) => {
            if m.get("sectionIdentifier").and_then(|s| s.as_str()) == Some("comment-item-section") {
                return Some(v);
            }
            m.values().find_map(comment_section)
        }
        Value::Array(a) => a.iter().find_map(comment_section),
        _ => None,
    }
}

pub fn parse_comments(v: &Value) -> Comments {
    let mut out = Comments::default();
    for m in v["frameworkUpdates"]["entityBatchUpdate"]["mutations"].as_array().into_iter().flatten() {
        let c = &m["payload"]["commentEntityPayload"];
        let Some(text) = c["properties"]["content"]["content"].as_str() else { continue };
        if c["properties"]["replyLevel"].as_u64().unwrap_or(0) > 0 {
            continue;
        }
        let s = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
        out.list.push(Comment { author: s(&c["author"]["displayName"]), text: text.to_string(), when: s(&c["properties"]["publishedTime"]), likes: s(&c["toolbar"]["likeCountNotliked"]), replies: s(&c["toolbar"]["replyCount"]) });
    }
    // page suivante : le dernier élément de la liste (les jetons des réponses sont plus profonds)
    for e in v["onResponseReceivedEndpoints"].as_array().into_iter().flatten() {
        for key in ["reloadContinuationItemsCommand", "appendContinuationItemsAction"] {
            if let Some(last) = e[key]["continuationItems"].as_array().and_then(|a| a.last()) {
                if let Some(t) = find(&last["continuationItemRenderer"], "token").and_then(|t| t.as_str()) {
                    out.next = Some(t.to_string());
                }
            }
        }
    }
    if let Some(h) = find(v, "commentsHeaderRenderer") {
        out.title = h["countText"]["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect()).unwrap_or_default();
        out.create = find(h, "createCommentParams").and_then(|p| p.as_str()).map(str::to_string);
    }
    out
}

impl Api {
    pub fn comments(&self, token: &str) -> Result<Comments, String> {
        self.post("next", json!({"continuation": token})).map(|v| parse_comments(&v))
    }
    /// 1 = J'aime, -1 = Je n'aime pas, 0 = retire l'avis.
    pub fn rate(&self, video_id: &str, like: i8) -> Result<(), String> {
        let end = match like {
            1 => "like/like",
            -1 => "like/dislike",
            _ => "like/removelike",
        };
        self.post(end, json!({"target": {"videoId": video_id}})).map(|_| ())
    }
    pub fn subscribe(&self, channel_id: &str, on: bool) -> Result<(), String> {
        let end = if on { "subscription/subscribe" } else { "subscription/unsubscribe" };
        self.post(end, json!({"channelIds": [channel_id]})).map(|_| ())
    }
    pub fn post_comment(&self, params: &str, text: &str) -> Result<(), String> {
        let v = self.post("comment/create_comment", json!({"createCommentParams": params, "commentText": text}))?;
        match v["actionResult"]["status"].as_str() {
            Some("STATUS_FAILED") => Err(tr!("non pris en compte").into()),
            _ => Ok(()),
        }
    }
}

impl App {
    fn send_action(&mut self, id: String, action: Action, run: impl FnOnce(&Api) -> Result<(), String> + Send + 'static) {
        let (api, tx, ctx) = (self.api.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = run(&api);
            let _ = tx.send(Msg::Action(id, action, r));
            ctx.request_repaint();
        });
    }

    /// Clic sur J'aime (`v` = 1) ou Je n'aime pas (-1) : un second clic retire l'avis.
    pub fn rate(&mut self, v: i8) {
        if self.login != Login::Ok {
            self.toast(tr!("Connecte ton compte pour faire ça."));
            return;
        }
        let Some(w) = self.watch.as_mut() else { return };
        let id = w.item.id.clone();
        let Some(s) = w.social.info.as_mut() else { return };
        let before = s.like;
        let new = if before == v { 0 } else { v };
        s.like = new;
        let target = id.clone();
        self.send_action(id, Action::Rate { before }, move |a| a.rate(&target, new));
    }

    pub fn toggle_subscribe(&mut self) {
        if self.login != Login::Ok {
            self.toast(tr!("Connecte ton compte pour faire ça."));
            return;
        }
        let Some(w) = self.watch.as_mut() else { return };
        let id = w.item.id.clone();
        let Some(s) = w.social.info.as_mut().filter(|s| !s.channel_id.is_empty()) else { return };
        let before = s.subscribed;
        s.subscribed = !before;
        let channel = s.channel_id.clone();
        // la page Abonnements n'est plus à jour
        self.feeds.remove("FEsubscriptions");
        self.send_action(id, Action::Subscribe { before }, move |a| a.subscribe(&channel, !before));
    }

    pub fn publish_comment(&mut self) {
        let Some(w) = self.watch.as_mut() else { return };
        let text = w.social.draft.trim().to_string();
        let Some(params) = w.social.comments.create.clone() else { return };
        if text.is_empty() || w.social.posting {
            return;
        }
        w.social.posting = true;
        let id = w.item.id.clone();
        let body = text.clone();
        self.send_action(id, Action::Comment { text }, move |a| a.post_comment(&params, &body));
    }

    pub fn action_done(&mut self, id: String, action: Action, r: Result<(), String>) {
        crate::store::log(&format!("compte {id} : {} : {}", match action {
            Action::Rate { .. } => "avis",
            Action::Subscribe { .. } => "abonnement",
            Action::Comment { .. } => "commentaire",
        }, r.as_ref().err().map(String::as_str).unwrap_or("envoyé")));
        let posted = matches!(action, Action::Comment { .. }) && r.is_ok();
        if let Some(w) = self.watch.as_mut().filter(|w| w.item.id == id) {
            match action {
                Action::Rate { before } => {
                    if let (Err(_), Some(s)) = (&r, w.social.info.as_mut()) {
                        s.like = before;
                    }
                }
                Action::Subscribe { before } => {
                    if let (Err(_), Some(s)) = (&r, w.social.info.as_mut()) {
                        s.subscribed = before;
                    }
                }
                Action::Comment { text } => {
                    w.social.posting = false;
                    if r.is_ok() {
                        w.social.draft.clear();
                        w.social.comments.list.insert(0, Comment { author: tr!("Toi").into(), text, ..Default::default() });
                    }
                }
            }
        }
        match r {
            Err(e) => self.toast(tr!("YouTube a refusé : {e}", e = e)),
            Ok(()) if posted => self.toast(tr!("Commentaire publié")),
            Ok(()) => {}
        }
    }

    /// Première page (`more` = faux) ou page suivante des commentaires de la vidéo en cours.
    pub fn load_comments(&mut self, more: bool) {
        let Some(w) = self.watch.as_mut() else { return };
        let token = if more { w.social.comments.next.clone() } else { w.social.info.as_ref().and_then(|s| s.comments_token.clone()) };
        let Some(token) = token else { return };
        if w.social.loading {
            return;
        }
        w.social.loading = true;
        w.social.asked = true;
        w.social.error = None;
        let id = w.item.id.clone();
        let (api, tx, ctx) = (self.api.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Comments(id, api.comments(&token), more));
            ctx.request_repaint();
        });
    }

    pub fn comments_loaded(&mut self, id: String, r: Result<Comments, String>, more: bool) {
        crate::store::log(&match &r {
            Ok(c) => format!("commentaires {id} : {}", c.list.len()),
            Err(e) => format!("commentaires {id} : erreur {e}"),
        });
        let Some(w) = self.watch.as_mut().filter(|w| w.item.id == id) else { return };
        w.social.loading = false;
        match r {
            Ok(c) if more => {
                w.social.comments.list.extend(c.list);
                w.social.comments.next = c.next;
            }
            Ok(c) => w.social.comments = c,
            Err(e) => w.social.error = Some(e),
        }
    }

    /// Sous le titre : la chaîne et S'abonner à gauche ; J'aime, Partager, Plus tard à droite.
    pub fn draw_owner(&mut self, ui: &mut Ui) {
        let Some(w) = self.watch.as_ref() else { return };
        let item = w.item.clone();
        let s = w.social.info.clone();
        let channel_id = if item.channel_id.is_empty() { w.info.as_ref().and_then(|i| i["channel_id"].as_str()).unwrap_or("").to_string() } else { item.channel_id.clone() };
        let p = self.pal;
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if !item.channel.is_empty() {
                let (r, pic) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let url = s.as_ref().map(|s| s.avatar.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| item.avatar.clone());
                self.avatar(ui, r.center(), 20.0, &item.channel, &url);
                let name = ui
                    .vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let n = ui.add(egui::Label::new(RichText::new(&item.channel).font(bold(15.0))).sense(Sense::click()));
                        if let Some(s) = s.as_ref().filter(|s| !s.subscribers.is_empty()) {
                            ui.label(RichText::new(&s.subscribers).size(12.0).color(p.muted));
                        }
                        n
                    })
                    .inner;
                let open = pic.clicked() || name.clicked();
                let tab = pic.middle_clicked() || name.middle_clicked();
                if (open || tab) && !channel_id.is_empty() {
                    self.open_channel(&channel_id, &item.channel, tab);
                }
            }
            let Some(s) = s else { return };
            if !s.channel_id.is_empty() {
                ui.add_space(10.0);
                let t = if s.subscribed { tr!("Abonné ✓") } else { tr!("S'abonner") };
                if pill(ui, &p, t, !s.subscribed).clicked() {
                    self.toggle_subscribe();
                }
            }
            ui.add_space(14.0);
            let like = if s.like_count.is_empty() { tr!("J'aime").to_string() } else { s.like_count.clone() };
            if pill(ui, &p, &format!("👍  {like}"), s.like == 1).on_hover_text(tr!("J'aime")).clicked() {
                self.rate(1);
            }
            if pill(ui, &p, "👎", s.like == -1).on_hover_text(tr!("Je n'aime pas")).clicked() {
                self.rate(-1);
            }
            if pill(ui, &p, tr!("↗ Partager"), false).on_hover_text(tr!("Copier le lien")).clicked() {
                self.copy_time_link();
            }
            if self.login == Login::Ok && pill(ui, &p, tr!("🕒 Plus tard"), false).clicked() {
                self.add_watch_later(&item);
            }
        });
    }

    /// Commentaires, sous la description.
    pub fn draw_comments(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let logged = self.login == Login::Ok;
        let Some(w) = self.watch.as_mut() else { return };
        if w.social.info.as_ref().is_none_or(|s| s.comments_token.is_none()) {
            return;
        }
        let mut publish = false;
        let mut more = false;
        let first = !w.social.asked;
        let st = &mut w.social;
        ui.add_space(12.0);
        let title = if st.comments.title.is_empty() { tr!("Commentaires").to_string() } else { st.comments.title.clone() };
        ui.label(RichText::new(title).size(16.0).strong());
        if logged && st.comments.create.is_some() {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 90.0).max(120.0);
                ui.add(egui::TextEdit::multiline(&mut st.draft).desired_rows(1).desired_width(width).hint_text(tr!("Ajouter un commentaire…")));
                publish = ui.add_enabled(!st.posting && !st.draft.trim().is_empty(), egui::Button::new(tr!("Publier"))).clicked();
            });
        }
        for c in &st.comments.list {
            ui.add_space(6.0);
            Frame::new().fill(p.side).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&c.author).size(12.5).strong());
                    ui.label(RichText::new(&c.when).size(12.0).color(p.muted));
                });
                ui.label(RichText::new(&c.text).size(13.5));
                let mut foot = Vec::new();
                if !c.likes.is_empty() {
                    foot.push(format!("👍 {}", c.likes));
                }
                if !c.replies.is_empty() && c.replies != "0" {
                    foot.push(tr!("{n} réponse|{n} réponses", n = c.replies));
                }
                if !foot.is_empty() {
                    ui.label(RichText::new(foot.join("   ·   ")).size(12.0).color(p.muted));
                }
            });
        }
        if st.loading {
            ui.add(egui::Spinner::new());
        } else if let Some(e) = &st.error {
            ui.label(RichText::new(tr!("Erreur : {e}", e = e)).color(p.del));
        } else if st.comments.next.is_some() {
            ui.add_space(6.0);
            more = ui.button(tr!("Plus de commentaires")).clicked();
        }
        ui.add_space(10.0);
        if first {
            self.load_comments(false);
        }
        if publish {
            self.publish_comment();
        }
        if more {
            self.load_comments(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etat_du_compte() {
        let v = json!({
            "a": {"segmentedLikeDislikeButtonViewModel": {
                "dislikeButtonViewModel": {"defaultButtonViewModel": {"buttonViewModel": {"title": "Je n'aime pas"}}},
                "likeButtonViewModel": {"defaultButtonViewModel": {"buttonViewModel": {"title": "19 M"}}}}},
            "b": {"subscribeButtonRenderer": {"channelId": "UCabc", "subscribed": false}},
            "c": [{"likeStatusEntity": {"likeStatus": "LIKE"}}, {"subscriptionStateEntity": {"subscribed": true}}],
            "d": {"itemSectionRenderer": {"sectionIdentifier": "comment-item-section", "contents": [{"continuationCommand": {"token": "T"}}]}}
        });
        let s = parse_social(&v);
        assert_eq!((s.like, s.like_count.as_str(), s.channel_id.as_str(), s.subscribed), (1, "19 M", "UCabc", true));
        assert_eq!(s.comments_token.as_deref(), Some("T"));
        assert_eq!(parse_social(&json!({})), Social::default());
    }

    #[test]
    fn page_de_commentaires() {
        let entity = |text: &str, level: u8| json!({"payload": {"commentEntityPayload": {
            "properties": {"content": {"content": text}, "publishedTime": "il y a 1 an", "replyLevel": level},
            "author": {"displayName": "@a"}, "toolbar": {"likeCountNotliked": "75 k", "replyCount": "3"}}}});
        let v = json!({
            "frameworkUpdates": {"entityBatchUpdate": {"mutations": [entity("un", 0), entity("réponse", 1), entity("deux", 0)]}},
            "onResponseReceivedEndpoints": [
                {"reloadContinuationItemsCommand": {"continuationItems": [{"commentsHeaderRenderer": {"countText": {"runs": [{"text": "2"}, {"text": " commentaires"}]}, "createRenderer": {"createCommentParams": "P"}}}]}},
                {"reloadContinuationItemsCommand": {"continuationItems": [{"commentThreadRenderer": {"continuationItemRenderer": {"token": "réponses"}}}, {"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "SUITE"}}}}]}}
            ]
        });
        let c = parse_comments(&v);
        assert_eq!(c.list.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["un", "deux"]);
        assert_eq!((c.title.as_str(), c.next.as_deref(), c.create.as_deref()), ("2 commentaires", Some("SUITE"), Some("P")));
    }
}
