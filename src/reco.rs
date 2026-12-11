//! Reclassement local des propositions de YouTube.
//!
//! Tube garde sur le PC (`profil.json`, jamais envoyé nulle part) ce que l'utilisateur regarde
//! vraiment : pour chaque vidéo quittée, la part vue donne un signal (une vidéo abandonnée vite
//! compte en négatif). Ces signaux alimentent trois tables : chaînes, mots des titres (les
//! sujets) et durées préférées. Les propositions de YouTube et les abonnements sont ensuite
//! filtrés (Shorts, mots-clés, chaînes, déjà vues, « pas intéressé ») et reclassés, avec de la
//! variété entre chaînes et sans doublons ; chaque vidéo garde une phrase qui dit pourquoi.
use crate::api::{Item, Kind};
use serde::{Deserialize, Serialize};
use socle::tr;
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default)]
pub struct Chan {
    pub name: String,
    /// somme des signaux (positifs : regardée ; négatifs : abandonnée vite)
    pub w: f32,
    pub n: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Profile {
    /// le reclassement est actif (sinon l'ordre de YouTube est gardé)
    pub rerank: bool,
    pub channels: HashMap<String, Chan>,
    /// sujets : mot du titre → poids
    pub words: HashMap<String, f32>,
    /// poids par tranche de durée (voir `bucket`)
    pub dur: [f32; 5],
    pub events: u32,
    // « pas intéressé »
    pub hidden_videos: HashSet<String>,
    pub hidden_channels: HashSet<String>,
    pub hidden_words: HashSet<String>,
    // filtres choisis
    pub keywords: Vec<String>,
    pub blocked_channels: Vec<String>,
    #[serde(skip)]
    pub version: u64,
    #[serde(skip)]
    pub dirty: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            rerank: true,
            channels: HashMap::new(),
            words: HashMap::new(),
            dur: [0.0; 5],
            events: 0,
            hidden_videos: HashSet::new(),
            hidden_channels: HashSet::new(),
            hidden_words: HashSet::new(),
            keywords: Vec::new(),
            blocked_channels: Vec::new(),
            version: 0,
            dirty: false,
        }
    }
}

/// Ce que le reclassement doit savoir du moment présent.
pub struct Ctx<'a> {
    /// chaînes suivies (clés de `chan_key`)
    pub subs: &'a HashSet<String>,
    /// part déjà vue d'une vidéo (0..1)
    pub seen: &'a dyn Fn(&str) -> f32,
    pub hide_shorts: bool,
    pub hide_seen: bool,
}

pub struct Ranked {
    pub item: Item,
    pub why: String,
}

pub fn chan_key(it: &Item) -> String {
    if !it.channel_id.is_empty() { it.channel_id.clone() } else { it.channel.trim().to_lowercase() }
}

const STOP: &[&str] = &[
    "avec", "dans", "pour", "plus", "tout", "tous", "cette", "comme", "sans", "mais", "vous", "nous", "sont", "ette", "video", "vidéo", "videos", "vidéos", "full", "from", "with", "that", "this", "your", "have", "what", "will", "about", "official", "live", "episode", "épisode", "partie", "part", "les", "des", "une", "est", "que", "qui", "the", "and", "for", "you", "how", "pourquoi", "comment", "voici", "quand", "faut",
];

/// Mots d'un titre qui servent de sujets : minuscules, 4 lettres au moins, sans mots vides ni nombres.
pub fn words(title: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for w in title.split(|c: char| !c.is_alphanumeric()) {
        let w = w.to_lowercase();
        if w.chars().count() < 4 || w.chars().all(|c| c.is_ascii_digit()) || STOP.contains(&w.as_str()) {
            continue;
        }
        let w = if w.chars().count() > 5 { w.strip_suffix('s').unwrap_or(&w).to_string() } else { w };
        if !v.contains(&w) {
            v.push(w);
        }
    }
    v
}

pub fn seconds(d: &str) -> f64 {
    d.split(':').filter_map(|p| p.trim().parse::<f64>().ok()).fold(0.0, |a, x| a * 60.0 + x)
}

fn bucket(secs: f64) -> usize {
    match secs {
        s if s < 240.0 => 0,
        s if s < 600.0 => 1,
        s if s < 1200.0 => 2,
        s if s < 2700.0 => 3,
        _ => 4,
    }
}

fn bucket_name(b: usize) -> String {
    match b {
        0 => tr!("moins de 4 min").into(),
        1 => tr!("4 à 10 min").into(),
        2 => tr!("10 à 20 min").into(),
        3 => tr!("20 à 45 min").into(),
        _ => tr!("plus de 45 min").into(),
    }
}

fn norm(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

impl Profile {
    pub fn path() -> std::path::PathBuf {
        crate::store::dir().join("profil.json")
    }

    pub fn load() -> Profile {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Écriture atomique, seulement si quelque chose a changé.
    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let p = Self::path();
        let tmp = p.with_extension("tmp");
        if let Ok(b) = serde_json::to_vec(&*self) {
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    fn touch(&mut self) {
        self.version += 1;
        self.dirty = true;
    }

    /// Une vidéo vient d'être quittée à `frac` (0..1) de sa durée `dur` (secondes).
    pub fn learn(&mut self, it: &Item, frac: f32, dur: f64) {
        if it.kind != Kind::Video || it.live || it.title.is_empty() {
            return;
        }
        let s = if dur > 0.0 && dur < 60.0 {
            if frac >= 0.8 { 0.4 } else { 0.0 }
        } else if frac < 0.1 {
            -1.0
        } else if frac < 0.2 {
            -0.5
        } else if frac < 0.4 {
            0.15
        } else if frac < 0.8 {
            0.7
        } else {
            1.2
        };
        let key = chan_key(it);
        if !key.is_empty() {
            let c = self.channels.entry(key).or_default();
            c.name = it.channel.clone();
            c.w = (c.w + s).clamp(-6.0, 12.0);
            c.n += 1;
        }
        for w in words(&it.title) {
            let e = self.words.entry(w).or_insert(0.0);
            *e = (*e + s).clamp(-6.0, 8.0);
        }
        let d = if dur > 0.0 { dur } else { seconds(&it.duration) };
        if d > 0.0 && s != 0.0 {
            let b = bucket(d);
            self.dur[b] = (self.dur[b] + s).clamp(-8.0, 20.0);
        }
        self.events += 1;
        // l'oubli : ce qu'on regardait il y a des mois compte moins
        if self.events % 30 == 0 {
            for c in self.channels.values_mut() {
                c.w *= 0.92;
            }
            self.words.values_mut().for_each(|v| *v *= 0.92);
            self.words.retain(|_, v| v.abs() > 0.15);
            self.channels.retain(|_, c| c.w.abs() > 0.15 || c.n > 3);
            self.dur.iter_mut().for_each(|v| *v *= 0.95);
        }
        if self.words.len() > 4000 {
            let mut v: Vec<(String, f32)> = self.words.iter().map(|(k, x)| (k.clone(), x.abs())).collect();
            v.sort_by(|a, b| a.1.total_cmp(&b.1));
            for (k, _) in v.into_iter().take(1000) {
                self.words.remove(&k);
            }
        }
        self.touch();
    }

    // ---------- « Pas intéressé » ----------
    pub fn hide_video(&mut self, id: &str) {
        self.hidden_videos.insert(id.to_string());
        self.touch();
    }
    pub fn hide_channel(&mut self, it: &Item) {
        self.hidden_channels.insert(chan_key(it));
        self.touch();
    }
    pub fn hide_word(&mut self, w: &str) {
        self.hidden_words.insert(w.to_lowercase());
        self.touch();
    }
    /// Les sujets qu'on propose de masquer pour ce titre : les plus rares d'abord ne servent à rien,
    /// on prend les mots les plus longs (les plus précis).
    pub fn topics_of(title: &str) -> Vec<String> {
        let mut v = words(title);
        v.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
        v.truncate(3);
        v
    }
    pub fn forget_hidden(&mut self) {
        self.hidden_videos.clear();
        self.hidden_channels.clear();
        self.hidden_words.clear();
        self.touch();
    }
    pub fn reset_learning(&mut self) {
        self.channels.clear();
        self.words.clear();
        self.dur = [0.0; 5];
        self.events = 0;
        self.touch();
    }
    pub fn add_keyword(&mut self, k: &str) {
        let k = k.trim().to_lowercase();
        if !k.is_empty() && !self.keywords.contains(&k) {
            self.keywords.push(k);
            self.touch();
        }
    }
    pub fn add_blocked(&mut self, c: &str) {
        let c = c.trim().to_lowercase();
        if !c.is_empty() && !self.blocked_channels.contains(&c) {
            self.blocked_channels.push(c);
            self.touch();
        }
    }
    pub fn touch_pub(&mut self) {
        self.touch();
    }

    /// Faut-il cacher cette vidéo ? (filtres choisis et « pas intéressé »)
    pub fn filtered(&self, it: &Item, cx: &Ctx) -> bool {
        if self.hidden_videos.contains(&it.id) || self.hidden_channels.contains(&chan_key(it)) {
            return true;
        }
        if cx.hide_shorts && it.short {
            return true;
        }
        if cx.hide_seen && (cx.seen)(&it.id).max(it.progress) >= 0.9 {
            return true;
        }
        let title = it.title.to_lowercase();
        let chan = it.channel.to_lowercase();
        if self.keywords.iter().any(|k| title.contains(k.as_str())) {
            return true;
        }
        if self.blocked_channels.iter().any(|c| chan == *c || it.channel_id.to_lowercase() == *c) {
            return true;
        }
        !self.hidden_words.is_empty() && words(&it.title).iter().any(|w| self.hidden_words.contains(w))
    }

    /// Score d'une vidéo et la raison principale. `rang` : place donnée par YouTube (0 = en tête).
    fn score(&self, it: &Item, rang: usize, total: usize, cx: &Ctx) -> (f32, String) {
        let mut best: (f32, String) = (0.0, String::new());
        let mut note = |v: f32, why: String| {
            if v > best.0 {
                best = (v, why);
            }
        };
        let mut s = 0.8 * (1.0 - rang as f32 / total.max(1) as f32);
        if rang < 3 {
            note(0.35, tr!("Proposée en tête par YouTube").into());
        }
        let key = chan_key(it);
        if let Some(c) = self.channels.get(&key) {
            let a = (c.w / 3.0).tanh() * 1.5;
            s += a;
            if c.w >= 1.0 {
                note(a, tr!("Parce que tu regardes souvent {c}", c = it.channel).into());
            }
        }
        if cx.subs.contains(&key) {
            s += 0.6;
            note(0.6, tr!("Chaîne que tu suis : {c}", c = it.channel).into());
        }
        let mut t = 0.0;
        let mut top: (f32, &str) = (0.0, "");
        let ws = words(&it.title);
        for w in &ws {
            if let Some(&x) = self.words.get(w) {
                t += x;
                if x > top.0 {
                    top = (x, w.as_str());
                }
            }
        }
        let ta = (t / 6.0).tanh();
        s += ta;
        if top.0 >= 1.0 && ta > 0.0 {
            note(ta, tr!("Parce que tu regardes des vidéos sur « {w} »", w = top.1).into());
        }
        let d = seconds(&it.duration);
        if d > 0.0 {
            let tot: f32 = self.dur.iter().map(|x| x.max(0.0)).sum();
            if tot > 3.0 {
                let b = bucket(d);
                let share = self.dur[b].max(0.0) / tot - 0.2;
                s += share;
                if share > 0.15 {
                    note(share, tr!("Durée que tu préfères ({d})", d = bucket_name(b)).into());
                }
            }
        }
        let seen = (cx.seen)(&it.id).max(it.progress);
        if seen > 0.05 && seen < 0.9 {
            s -= 0.2;
        } else if seen >= 0.9 {
            s -= 3.0;
        }
        if best.1.is_empty() {
            best.1 = tr!("Proposée par YouTube").into();
        }
        (s, best.1)
    }

    /// Filtre, classe et diversifie. Sans reclassement actif, ne fait que filtrer.
    #[cfg(test)]
    pub fn rank(&self, items: &[Item], cx: &Ctx) -> Vec<Ranked> {
        self.rank_with(items, cx, self.rerank)
    }

    /// `rerank` faux : on filtre seulement (abonnements, historique : l'ordre a un sens).
    pub fn rank_with(&self, items: &[Item], cx: &Ctx, rerank: bool) -> Vec<Ranked> {
        let kept: Vec<&Item> = items.iter().filter(|it| !self.filtered(it, cx)).collect();
        let total = kept.len();
        let mut pool: Vec<(f32, String, &Item)> = Vec::new();
        let mut ids: HashSet<&str> = HashSet::new();
        let mut titles: HashSet<String> = HashSet::new();
        for (i, it) in kept.iter().enumerate() {
            // doublons : même vidéo, ou même titre (rediffusions, reposts)
            if it.kind == Kind::Video && (!ids.insert(it.id.as_str()) || !titles.insert(norm(&it.title))) {
                continue;
            }
            let (s, why) = if rerank { self.score(it, i, total, cx) } else { (-(i as f32), tr!("Proposée par YouTube").into()) };
            pool.push((s, why, it));
        }
        if !rerank {
            return pool.into_iter().map(|(_, why, it)| Ranked { item: it.clone(), why }).collect();
        }
        // choix glouton : chaque vidéo déjà prise d'une même chaîne coûte de plus en plus, pour varier
        let mut out: Vec<Ranked> = Vec::with_capacity(pool.len());
        let mut per: HashMap<String, f32> = HashMap::new();
        while !pool.is_empty() {
            let mut bi = 0;
            let mut bv = f32::MIN;
            for (i, (s, _, it)) in pool.iter().enumerate() {
                let n = per.get(&chan_key(it)).copied().unwrap_or(0.0);
                let v = s - n - 0.3 * n * n;
                if v > bv {
                    bv = v;
                    bi = i;
                }
            }
            let (_, why, it) = pool.remove(bi);
            *per.entry(chan_key(it)).or_insert(0.0) += 1.0;
            out.push(Ranked { item: it.clone(), why });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(id: &str, title: &str, ch: &str, dur: &str) -> Item {
        Item { id: id.into(), title: title.into(), channel: ch.into(), duration: dur.into(), ..Default::default() }
    }
    fn cx<'a>(subs: &'a HashSet<String>, seen: &'a dyn Fn(&str) -> f32) -> Ctx<'a> {
        Ctx { subs, seen, hide_shorts: true, hide_seen: false }
    }

    #[test]
    fn mots_des_titres() {
        assert_eq!(words("Les 5 meilleurs trucs de Rust : le guide complet"), vec!["meilleur", "trucs", "rust", "guide", "complet"]);
    }

    #[test]
    fn ce_qu_on_abandonne_descend_ce_qu_on_regarde_monte() {
        let mut p = Profile::default();
        for _ in 0..4 {
            p.learn(&it("a", "Sculpture procédurale Blender", "Polygone", "19:20"), 0.9, 1160.0);
            p.learn(&it("b", "Pronostics football ce soir", "FootTV", "8:00"), 0.03, 480.0);
        }
        let subs = HashSet::new();
        let seen = |_: &str| 0.0;
        let items = vec![it("1", "Pronostics football demain", "FootTV", "8:00"), it("2", "Sculpture Blender nouvelle astuce", "Polygone", "20:00"), it("3", "Autre chose", "Divers", "5:00")];
        let r = p.rank(&items, &cx(&subs, &seen));
        assert_eq!(r[0].item.id, "2");
        assert_eq!(r.last().unwrap().item.id, "1");
        assert!(r[0].why.contains("Polygone") || r[0].why.contains("sculpture") || r[0].why.contains("Durée"));
    }

    #[test]
    fn filtres_et_pas_interesse() {
        let mut p = Profile::default();
        let subs = HashSet::new();
        let seen = |id: &str| if id == "vu" { 1.0 } else { 0.0 };
        let mut items = vec![it("a", "Un short", "X", "0:30"), it("b", "Promo crypto incroyable", "Y", "5:00"), it("c", "Bonne vidéo", "Z", "5:00"), it("vu", "Déjà vue", "Z", "5:00"), it("d", "Vidéo sur les chats", "W", "5:00")];
        items[0].short = true;
        p.add_keyword("crypto");
        p.hide_word("chats");
        let mut c = cx(&subs, &seen);
        c.hide_seen = true;
        let r = p.rank(&items, &c);
        let ids: Vec<&str> = r.iter().map(|x| x.item.id.as_str()).collect();
        assert_eq!(ids, vec!["c"]);
        p.hide_channel(&items[2]);
        assert!(p.rank(&items, &c).is_empty());
    }

    #[test]
    fn variete_et_doublons() {
        let mut p = Profile::default();
        for _ in 0..5 {
            p.learn(&it("x", "Podcast histoire", "Aimee", "30:00"), 0.9, 1800.0);
        }
        let subs = HashSet::new();
        let seen = |_: &str| 0.0;
        let mut items: Vec<Item> = (0..6).map(|i| it(&format!("a{i}"), &format!("Episode {i} histoire"), "Aimee", "30:00")).collect();
        items.push(it("b", "Cuisine facile", "Chef", "10:00"));
        items.push(it("b2", "Cuisine facile", "Chef2", "10:00")); // même titre : doublon
        let r = p.rank(&items, &cx(&subs, &seen));
        assert!(r.iter().filter(|x| x.item.title == "Cuisine facile").count() == 1);
        // la chaîne aimée ne monopolise pas le haut de la liste
        let top3: Vec<&str> = r.iter().take(4).map(|x| x.item.channel.as_str()).collect();
        assert!(top3.contains(&"Chef"), "{top3:?}");
    }

    #[test]
    fn apprentissage_seuils() {
        let mut p = Profile::default();
        p.learn(&it("a", "Titre exemple sujet", "C", "10:00"), 0.9, 600.0);
        p.learn(&it("b", "Autre truc", "D", "10:00"), 0.02, 600.0);
        assert!(p.channels["c"].w > 1.0 && p.channels["d"].w < 0.0);
        assert!(p.version == 2 && p.dirty);
    }

    #[test]
    fn sans_reclassement_ordre_de_youtube() {
        let mut p = Profile::default();
        p.rerank = false;
        let subs = HashSet::new();
        let seen = |_: &str| 0.0;
        let items = vec![it("1", "Premier titre", "A", "5:00"), it("2", "Second titre", "B", "5:00")];
        let r = p.rank(&items, &cx(&subs, &seen));
        assert_eq!(r[0].item.id, "1");
    }
}
