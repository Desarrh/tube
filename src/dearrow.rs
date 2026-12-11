//! DeArrow : titres et miniatures moins racoleurs, proposés par la communauté.
//! Comme SponsorBlock, la demande ne donne qu'un préfixe de 4 caractères du SHA-256 de la vidéo.
//! (La miniature choisie, elle, est fabriquée par leur serveur à partir de l'identifiant.)
use crate::app::{App, Msg};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Brand {
    pub title: Option<String>,
    pub thumb: Option<String>,
}

/// Première proposition validée (verrouillée, ou sans vote négatif) qui n'est pas l'originale.
fn best(list: &Value) -> Option<&Value> {
    let first = list.as_array()?.first()?;
    let trusted = first["locked"].as_bool() == Some(true) || first["votes"].as_i64().unwrap_or(-1) >= 0;
    (trusted && first["original"].as_bool() != Some(true)).then_some(first)
}

pub fn parse(v: &Value, id: &str) -> Brand {
    let e = &v[id];
    Brand {
        // « > » marque un mot dont il ne faut pas changer la casse : on l'enlève à l'affichage
        title: best(&e["titles"]).and_then(|t| t["title"].as_str()).map(|t| t.split_whitespace().map(|w| w.strip_prefix('>').filter(|w| !w.is_empty()).unwrap_or(w)).collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty()),
        thumb: best(&e["thumbnails"]).and_then(|t| t["timestamp"].as_f64()).map(|at| format!("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID={id}&time={at}")),
    }
}

impl App {
    /// Ce que DeArrow propose pour cette vidéo (`None` : coupé, rien trouvé ou pas encore arrivé).
    /// La demande part au premier affichage, six à la fois au plus.
    pub fn brand(&mut self, id: &str) -> Option<Brand> {
        if !self.s.dearrow || id.len() != 11 {
            return None;
        }
        if let Some(b) = self.brands.get(id) {
            return b.clone().filter(|b| *b != Brand::default());
        }
        if self.brands.values().filter(|b| b.is_none()).count() >= 6 {
            return None;
        }
        self.brands.insert(id.to_string(), None);
        let (api, tx, ctx, id) = (self.api.clone(), self.tx.clone(), self.ctx.clone(), id.to_string());
        std::thread::spawn(move || {
            let hash = format!("{:x}", Sha256::digest(id.as_bytes()));
            let b = api.get_json(&format!("https://sponsor.ajay.app/api/branding/{}", &hash[..4])).map(|v| parse(&v, &id)).unwrap_or_default();
            let _ = tx.send(Msg::Brand(id, b));
            ctx.request_repaint();
        });
        None
    }

    /// Titre à afficher, miniature de remplacement, et « DeArrow a quelque chose » (pour le bouton).
    pub fn shown(&mut self, id: &str, title: &str) -> (String, Option<String>, bool) {
        match self.brand(id) {
            Some(b) if !self.originals.contains(id) => (b.title.unwrap_or_else(|| title.to_string()), b.thumb, true),
            Some(_) => (title.to_string(), None, true),
            None => (title.to_string(), None, false),
        }
    }

    pub fn toggle_original(&mut self, id: &str) {
        if !self.originals.remove(id) {
            self.originals.insert(id.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn propositions_validees_seulement() {
        let v = json!({"abc": {
            "titles": [{"title": "Un >iPhone testé", "votes": 2, "original": false}],
            "thumbnails": [{"timestamp": 12.5, "votes": -1, "locked": false}]
        }, "def": {"titles": [{"title": "x", "original": true, "votes": 5}], "thumbnails": [{"timestamp": 3.0, "locked": true, "votes": -4}]}});
        assert_eq!(parse(&v, "abc"), Brand { title: Some("Un iPhone testé".into()), thumb: None });
        let d = parse(&v, "def");
        assert_eq!(d.title, None);
        assert!(d.thumb.unwrap().ends_with("videoID=def&time=3"));
        assert_eq!(parse(&v, "zzz"), Brand::default());
    }
}
