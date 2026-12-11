"""Worker yt-dlp persistant de Tube : une requête JSON par ligne sur stdin, une réponse par ligne sur stdout.
Garder le module chargé évite ~1,5 s de démarrage par vidéo et réutilise les caches de yt-dlp.
Les extractions passent une à une, par priorité (clic, puis survol, puis préchargement)."""
import json, os, re, sys, time, threading, queue, itertools, http.cookiejar
sys.stdout.reconfigure(encoding="utf-8")
sys.stdin.reconfigure(encoding="utf-8")
import yt_dlp

COOKIES = os.environ.get("TUBE_COOKIES", "")


def make(auth, skip_hls=True):
    o = {"quiet": True, "no_warnings": True, "skip_download": True, "noplaylist": True, "noprogress": True,
         # pas de flux du début pour les directs : seulement le bord du direct
         "live_from_start": False}
    if skip_hls:
        # pas de manifeste HLS pour les vidéos (Tube lit les flux https) : ~1,7 s de gagnées par
        # extraction. Un direct n'a QUE du HLS : il échoue ici (« No video formats ») et repasse
        # par l'instance complète (voir `run`).
        o["extractor_args"] = {"youtube": {"skip": ["hls"]}}
    if auth and COOKIES and os.path.isfile(COOKIES):
        o["cookiefile"] = COOKIES
    return yt_dlp.YoutubeDL(o)


GEN = [0]  # incrémenté par « reload » : chaque fil recrée ses instances
local = threading.local()


def inst():
    """Instances yt-dlp du fil courant : anonyme d'abord (≈ 2× plus rapide, mêmes qualités),
    le compte seulement si la vidéo l'exige ; « mweb » pour les directs (vidéo et son mêlés)."""
    if getattr(local, "gen", -1) != GEN[0]:
        local.anon, local.auth = make(False), make(True)
        local.authfull = make(True, False)
        local.live = yt_dlp.YoutubeDL({"quiet": True, "no_warnings": True, "skip_download": True, "noplaylist": True,
                                       "extractor_args": {"youtube": {"player_client": ["mweb"]}}})
        local.gen = GEN[0]
    return local


NEEDS_AUTH = ("sign in", "age", "members", "private", "confirm", "inappropriate", "premium")


def run(url, quick, full):
    """Extraction rapide (sans HLS) ; si elle ne trouve aucun format, c'est un direct, une
    première ou un direct tout juste fini (HLS seulement) : on refait avec le HLS."""
    try:
        return quick.extract_info(url, download=False)
    except Exception as e:
        if "no video formats" not in str(e).lower():
            raise
        return full.extract_info(url, download=False)


def extract(url, refused=False):
    i = inst()
    # adresses anonymes refusées (403) : on redemande avec le compte, s'il y en a un
    info = None
    if refused and COOKIES and os.path.isfile(COOKIES):
        try:
            info = run(url, i.auth, i.authfull)
        except Exception:
            pass  # compte refusé lui aussi : nouvelle tentative anonyme
    if info is None:
        try:
            # repli anonyme : client « mweb », dont le HLS mêle vidéo et son (directs)
            info = run(url, i.anon, i.live)
        except Exception as e:
            if not any(k in str(e).lower() for k in NEEDS_AUTH):
                raise
            info = run(url, i.auth, i.authfull)
    keep = ("format_id", "ext", "vcodec", "acodec", "height", "width", "fps", "tbr", "url", "dynamic_range", "format_note", "language", "language_preference")
    fm = [{k: f.get(k) for k in keep} for f in info.get("formats", []) if f.get("protocol") == "https" and f.get("url")]
    # planches d'aperçu (vignettes au survol de la barre de progression) : 160×90 de préférence
    sb = None
    sbs = [f for f in info.get("formats", []) if str(f.get("format_id", "")).startswith("sb") and f.get("fragments")]
    if sbs:
        f = min(sbs, key=lambda f: abs((f.get("width") or 0) - 160))
        sb = {"w": f.get("width"), "h": f.get("height"), "rows": f.get("rows"), "cols": f.get("columns"), "fps": f.get("fps"),
              "urls": [x.get("url") for x in f["fragments"]]}
    # direct : listes HLS ; on préfère les flux où vidéo et son sont mêlés (une seule horloge)
    hls = []
    if info.get("is_live"):
        fmts = info.get("formats", [])
        def muxed(fs):
            return [f for f in fs if str(f.get("protocol", "")).startswith("m3u8") and f.get("url")
                    and f.get("vcodec") not in (None, "none") and f.get("acodec") not in (None, "none")]
        if not muxed(fmts):
            try:
                fmts = i.live.extract_info(url, download=False).get("formats", []) or fmts
            except Exception:
                pass
        hls = [{k: f.get(k) for k in ("format_id", "height", "fps", "tbr", "url", "vcodec", "acodec")} for f in fmts
               if str(f.get("protocol", "")).startswith("m3u8") and f.get("url")]
    # sous-titres (JSON3) : manuels, plus automatiques d'origine et traductions auto fr / en
    subs = []
    orig = info.get("language")
    for lang, fs in (info.get("subtitles") or {}).items():
        u = next((f.get("url") for f in fs if f.get("ext") == "json3"), None)
        if u and lang != "live_chat":
            subs.append({"lang": lang, "name": fs[0].get("name") or lang, "url": u, "auto": False, "translated": False})
    auto = info.get("automatic_captions") or {}
    have = {s["lang"].split("-")[0] for s in subs}
    for key in [k for k in auto if k.endswith("-orig")] + ["fr", "en"]:
        fs = auto.get(key)
        lang = key.replace("-orig", "")
        if not fs or lang.split("-")[0] in have:
            continue
        u = next((f.get("url") for f in fs if f.get("ext") == "json3"), None)
        if u:
            have.add(lang.split("-")[0])
            subs.append({"lang": lang, "name": fs[0].get("name") or lang, "url": u, "auto": True,
                         "translated": not key.endswith("-orig") and lang != orig})
    return {
        "subs": subs,
        # « les plus revus » : intensité de relecture par tranche de la vidéo
        "heatmap": [{"start": h.get("start_time"), "end": h.get("end_time"), "value": h.get("value")} for h in (info.get("heatmap") or [])],
        "id": info.get("id"), "title": info.get("title"), "duration": info.get("duration"),
        "channel": info.get("channel") or info.get("uploader"), "channel_id": info.get("channel_id"),
        "description": info.get("description") or "", "views": info.get("view_count"),
        "upload_date": info.get("upload_date"), "is_live": bool(info.get("is_live")),
        "chapters": [{"start": c.get("start_time"), "title": c.get("title")} for c in (info.get("chapters") or [])],
        "categories": info.get("categories") or [],
        "formats": fm, "storyboard": sb, "hls": hls,
    }


def import_cookies(src, out, browser="opera"):
    from yt_dlp.cookies import extract_cookies_from_browser
    if browser not in ("opera", "chrome", "edge"):
        raise ValueError(f"navigateur non pris en charge : {browser}")
    jar = extract_cookies_from_browser(browser, profile=src)
    keep = http.cookiejar.MozillaCookieJar(out)
    n = 0
    for c in jar:
        # youtube.com seulement : il porte toute la session YouTube (SID, SAPISID, __Secure-3P*…).
        # Les cookies google.com ouvriraient le reste du compte (Gmail, Drive…) : jamais copiés.
        if c.domain.endswith("youtube.com"):
            keep.set_cookie(c)
            n += 1
    keep.save(ignore_discard=True, ignore_expires=True)
    return {"count": n}


def human(msg):
    """Message d'erreur lisible à la place de la trace brute de yt-dlp."""
    m = re.sub(r"\x1b\[[0-9;]*m", "", msg).strip()
    low = m.lower()
    if "live event will begin" in low or "premieres in" in low:
        when = re.search(r"(?:begin|premieres) in ([^.;]+)", m)
        return "Ce direct n'a pas encore commencé" + (f" (début dans {when.group(1).strip()})" if when else "") + "."
    for keys, text in [
        (("no video formats",), "Aucun flux lisible pour cette vidéo (direct tout juste terminé, encore en traitement chez YouTube ?). Réessaie dans quelques minutes."),
        (("private video",), "Vidéo privée."),
        (("members-only", "join this channel"), "Vidéo réservée aux membres de la chaîne."),
        (("confirm your age", "inappropriate", "age-restricted"), "Vidéo soumise à une limite d'âge : il faut être connecté."),
        (("not a bot",), "YouTube demande une vérification anti-robot : reconnecte le compte."),
        (("video unavailable", "video is unavailable", "has been removed", "terminated"), "Vidéo indisponible ou supprimée."),
        (("not available in your country",), "Vidéo non disponible dans ce pays."),
        (("timed out", "getaddrinfo", "connection reset", "unable to download"), "Problème de réseau pendant l'extraction. Réessaie."),
    ]:
        if any(k in low for k in keys):
            return text
    # sinon : la cause, sans le préfixe « ERROR: [youtube] id: » ni l'invitation à signaler un bug
    m = re.sub(r"^ERROR:\s*(\[[^\]]+\]\s*)?[\w-]{11}:\s*", "", m)
    return m.split("; please report")[0].strip()


out_lock = threading.Lock()
# Extractions de fond UNE à la fois : plusieurs en parallèle donnent des adresses bridées (~100 Ko/s).
# File à priorité : 1 = survol, 2 = préchargement ; un clic (0) passe tout de suite, dans son
# propre fil ; résultats récents réutilisés.
jobs = queue.PriorityQueue()
order = itertools.count()
recent = {}


def reply(rid, out, t):
    out["id"] = rid
    out["secs"] = round(time.time() - t, 2)
    line = json.dumps(out, ensure_ascii=False)
    with out_lock:
        print(line, flush=True)


running = {}  # adresse -> Event : extraction en cours (une seule par vidéo, même à deux fils)
running_lock = threading.Lock()


def extract_once(url, fresh=False):
    """Résultat récent (< 120 s), sinon celui d'une extraction déjà en cours pour cette vidéo
    (un clic pendant le survol n'en relance pas une deuxième), sinon une nouvelle extraction."""
    with running_lock:
        # adresses refusées par YouTube : on ne resert pas le même résultat
        if fresh:
            recent.pop(url, None)
        hit = recent.get(url)
        if hit and time.time() - hit[0] < 120:
            return hit[1]
        ev = running.get(url)
        mine = ev is None
        if mine:
            ev = running[url] = threading.Event()
    if not mine:
        ev.wait(90)
        hit = recent.get(url)
        if hit:
            return hit[1]
        return extract(url)  # l'autre a échoué : on réessaie nous-mêmes
    try:
        res = extract(url, fresh)
        with running_lock:
            now = time.time()
            for k in [k for k, v in recent.items() if now - v[0] >= 120]:
                del recent[k]
            recent[url] = (now, res)
        return res
    finally:
        with running_lock:
            running.pop(url, None)
        ev.set()


def handle(req):
    t = time.time()
    rid = req.get("id", 0)
    try:
        cmd = req.get("cmd")
        if cmd == "extract":
            res = extract_once(req["url"], req.get("fresh", False))
        elif cmd == "import":
            res = import_cookies(req["src"], req["out"], req.get("browser", "opera"))
        elif cmd == "reload":
            GEN[0] += 1
            res = {}
        elif cmd == "version":
            res = {"version": yt_dlp.version.__version__}
        else:
            raise ValueError(f"commande inconnue {cmd}")
        out = {"ok": True, "res": res}
    except Exception as e:
        out = {"ok": False, "error": human(str(e))}
    reply(rid, out, t)


def extractor():
    while True:
        _, _, req = jobs.get()
        handle(req)


# Les clics ont leurs propres fils, PERSISTANTS : les instances yt-dlp (donc leurs caches et
# leurs connexions) sont propres à chaque fil. Un fil neuf par clic coûtait 2 à 4 s.
clicks = queue.Queue()


def clicker():
    inst()  # prêtes avant le premier clic
    while True:
        handle(clicks.get())


threading.Thread(target=extractor, daemon=True).start()
for _ in range(2):
    threading.Thread(target=clicker, daemon=True).start()
for line in sys.stdin:
    try:
        req = json.loads(line)
    except Exception:
        continue
    if req.get("cmd") == "extract" and req.get("prio", 0) > 0:
        jobs.put((req.get("prio", 0), next(order), req))
    elif req.get("cmd") == "extract":
        # clic : tout de suite, sans attendre l'extraction de fond en cours
        clicks.put(req)
    else:
        threading.Thread(target=handle, args=(req,), daemon=True).start()
