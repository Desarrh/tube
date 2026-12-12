//! Mode démo (TUBE_DEMO=1, implique le mode test) : captures d'écran avec des données inventées.
//! Aucun cookie lu ni copié, aucune requête réseau : flux, chaînes et images viennent d'ici.
use crate::api::{Channel, Item, Kind, Page};

pub fn on() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var_os("TUBE_DEMO").is_some())
}

const CHANNELS: [&str; 10] = ["Pixel Garden", "Morning Pasta Lab", "Tiny Workshop", "Northern Trails", "Synth Corner", "Code with Sam", "Paper Planes Co", "Weekend Woodcraft", "Orbit Notes", "Quiet Piano Hour"];

const TITLES: [(&str, usize, &str); 24] = [
    ("Building a tiny weather station", 2, "18:42"),
    ("Fresh pasta in 15 minutes, no machine", 1, "12:05"),
    ("I planted a balcony garden in one weekend", 0, "21:17"),
    ("A quiet hike above the clouds", 3, "27:33"),
    ("Making a drum loop from kitchen sounds", 4, "9:48"),
    ("Rust for beginners: ownership in 10 minutes", 5, "10:12"),
    ("The paper plane that flies 30 meters", 6, "14:09"),
    ("Hand-cut dovetails, start to finish", 7, "32:50"),
    ("What a telescope really sees from a city", 8, "16:24"),
    ("Two hours of calm piano for focus", 9, "2:01:15"),
    ("Pixel art sunset, step by step", 0, "11:38"),
    ("Lemon ricotta gnocchi", 1, "8:57"),
    ("Soldering for absolute beginners", 2, "24:06"),
    ("Camping by a frozen lake", 3, "19:44"),
    ("Five synth patches everyone should know", 4, "13:21"),
    ("Writing a tiny HTTP server from scratch", 5, "35:02"),
    ("Folding a glider with one sheet", 6, "7:15"),
    ("Restoring an old workbench", 7, "28:40"),
    ("Mapping the Moon with a phone camera", 8, "12:59"),
    ("Rainy evening piano", 9, "1:03:30"),
    ("Watering plants automatically with a microcontroller", 2, "22:11"),
    ("Sunday tomato sauce, slow and simple", 1, "15:36"),
    ("Low-poly island in an afternoon", 0, "17:03"),
    ("Night sky timelapse from the mountains", 3, "6:28"),
];

const AGO: [&str; 8] = ["2 hours ago", "5 hours ago", "1 day ago", "2 days ago", "4 days ago", "1 week ago", "2 weeks ago", "1 month ago"];
const VIEWS: [&str; 8] = ["12K views", "3.4K views", "185K views", "48K views", "920 views", "1.2M views", "27K views", "6.1K views"];

fn video(n: usize) -> Item {
    let (title, ch, dur) = TITLES[n % TITLES.len()];
    Item {
        kind: Kind::Video,
        id: format!("demo{n:07}"),
        title: title.into(),
        channel: CHANNELS[ch].into(),
        meta: format!("{} • {}", VIEWS[n % 8], AGO[(n * 3) % 8]),
        duration: dur.into(),
        thumb: format!("demo:t:{n}"),
        channel_id: format!("UCdemo{ch}"),
        avatar: format!("demo:a:{ch}"),
        ..Default::default()
    }
}

fn playlist(n: usize, title: &str, count: u32) -> Item {
    Item { kind: Kind::Playlist, id: format!("PLdemo{n}"), title: title.into(), channel: "Alex".into(), meta: format!("{count} videos"), thumb: format!("demo:t:{}", n + 7), ..Default::default() }
}

/// Page inventée pour une clé de flux (`FEwhat_to_watch`, `search:…`, `chan:…`, `VL…`).
pub fn page(key: &str) -> Page {
    let range = |a: usize, n: usize| (a..a + n).map(video).collect::<Vec<_>>();
    let items = match key {
        "FEwhat_to_watch" => range(0, 24),
        "FEsubscriptions" => (0..24).map(|i| video((i * 5) % 24)).collect(),
        "VLWL" => range(10, 9),
        "FEhistory" => {
            let mut v = range(4, 12);
            for (i, it) in v.iter_mut().enumerate() {
                it.progress = [1.0, 0.35, 0.8, 0.1][i % 4];
            }
            v
        }
        "FEplaylist_aggregation" => vec![playlist(1, "Weekend projects", 14), playlist(2, "Cooking ideas", 22), playlist(3, "Focus music", 9), playlist(4, "Electronics basics", 17), playlist(5, "Hiking trips", 6)],
        k if k.starts_with("chan:UCdemo") => {
            let c: usize = k[11..].parse().unwrap_or(0);
            (0..TITLES.len()).filter(|i| TITLES[*i].1 == c).map(video).collect()
        }
        k if k.starts_with("search:") => {
            let q = k[7..].to_lowercase();
            let words: Vec<&str> = q.split_whitespace().collect();
            let mut v: Vec<Item> = (0..TITLES.len()).filter(|i| words.iter().any(|w| TITLES[*i].0.to_lowercase().contains(w))).map(video).collect();
            for x in (0..8).map(|i| video(i + 3)) {
                if !v.iter().any(|y| y.id == x.id) {
                    v.push(x);
                }
            }
            v
        }
        _ => range(2, 8),
    };
    Page { items, cont: None, logged_in: Some(true), chips: Vec::new() }
}

pub fn channels() -> Vec<Channel> {
    CHANNELS.iter().enumerate().map(|(i, n)| Channel { id: format!("UCdemo{i}"), name: n.to_string(), avatar: format!("demo:a:{i}") }).collect()
}

/// Image inventée (`demo:t:N` miniature 16:9, `demo:a:N` photo de chaîne), dessinée ici en PNG.
pub fn image(url: &str) -> Option<Vec<u8>> {
    let mut p = url.strip_prefix("demo:")?.split(':');
    let (kind, n) = (p.next()?, p.next()?.parse::<u32>().ok()?);
    let (w, h) = if kind == "a" { (96, 96) } else { (640, 360) };
    let hue = |k: u32| -> [f32; 3] {
        let h = ((n * 47 + k * 113) % 360) as f32 / 360.0;
        [0.0f32, 1.0, 2.0].map(|i| 0.25 + 0.3 * (1.0 + (std::f32::consts::TAU * (h + i / 3.0)).cos()))
    };
    let (a, b, c) = (hue(0), hue(1), hue(2));
    let cx = if kind == "a" { w as f32 / 2.0 } else { w as f32 * (0.3 + (n % 5) as f32 * 0.1) };
    let (cy, r) = if kind == "a" { (h as f32 * 0.45, 0.0) } else { (h as f32 * (0.28 + (n % 3) as f32 * 0.1), h as f32 * (0.12 + (n % 4) as f32 * 0.05)) };
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let t = (x as f32 / w as f32 * 0.6 + y as f32 / h as f32 * 0.4).clamp(0.0, 1.0);
        let mut px = [0.0f32; 3];
        for i in 0..3 {
            px[i] = a[i] * (1.0 - t) + b[i] * t;
        }
        let (dx, dy) = (x as f32 - cx, y as f32 - cy);
        let d = (dx * dx + dy * dy).sqrt();
        // disque (« soleil ») et collines
        if kind != "a" && d < r {
            px = px.map(|v| v * 0.3 + 0.7);
        }
        let fx = x as f32 / w as f32;
        let hill = if n % 2 == 0 {
            h as f32 * (0.72 + 0.08 * ((fx * 6.0 + n as f32).sin()))
        } else {
            // montagnes en dents de scie
            let k = (fx * (3.0 + (n % 3) as f32) + n as f32 * 0.37).fract();
            h as f32 * (0.55 + 0.3 * (2.0 * k - 1.0).abs())
        };
        if kind != "a" && (y as f32) > hill {
            px = [c[0] * 0.6, c[1] * 0.6, c[2] * 0.6];
        }
        if kind == "a" && d < 30.0 {
            px = px.map(|v| v * 0.4 + 0.6);
        }
        image::Rgb(px.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}
