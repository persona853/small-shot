//! Everything that knows about YouTube.
use crate::net::Client;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36";
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp";

#[derive(Clone, Default, Debug)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub len: String,
    pub info: String,
    pub pos: u32,
}

impl Video {
    pub fn to_json(&self) -> Value {
        json!({"id": self.id, "title": self.title, "channel": self.channel,
               "len": self.len, "info": self.info, "pos": self.pos})
    }
    pub fn from_json(v: &Value) -> Video {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Video { id: s("id"), title: s("title"), channel: s("channel"), len: s("len"),
                info: s("info"), pos: v["pos"].as_u64().unwrap_or(0) as u32 }
    }
}

#[derive(Clone, Debug)]
pub struct Format {
    pub h: u32,
    pub fps: u32,
    pub video: bool,
    pub audio: bool,
    pub muxed: bool,
    pub rate: u32,
    pub url: String,
    pub original: bool,
}

#[derive(Clone, Debug)]
pub struct Links {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub dur: u32,
    pub formats: Vec<Format>,
    pub ua: String,
    pub backup: bool,
    pub tracks: Vec<Track>,
}

/// One subtitle language. `key` is what gets remembered: "it", or "t:it" for a translation.
#[derive(Clone, Debug)]
pub struct Track {
    pub key: String,
    pub name: String,
    pub auto: bool,
    pub url: String,
}

/// One subtitle, times in milliseconds.
pub struct Cue {
    pub from: u32,
    pub to: u32,
    pub text: String,
}

pub fn parse_cues(v: &Value, auto: bool) -> Vec<Cue> {
    let mut out: Vec<Cue> = vec![];
    for e in v["events"].as_array().into_iter().flatten() {
        let text: String = e["segs"].as_array().into_iter().flatten().filter_map(|s| s["utf8"].as_str()).collect();
        let text = text.trim();
        let from = e["tStartMs"].as_u64().unwrap_or(0) as u32;
        if text.is_empty() {
            continue;
        }
        // Automatic ones scroll and overlap, so end each when the next begins.
        if let (true, Some(last)) = (auto, out.last_mut()) {
            last.to = last.to.min(from);
        }
        let long = e["dDurationMs"].as_u64().unwrap_or(3000).min(60_000) as u32;
        out.push(Cue { from, to: from + long, text: text.into() });
    }
    out.sort_by_key(|c| c.from);
    out
}

pub fn data_dir() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share")
}
pub fn cache_dir() -> PathBuf {
    base("XDG_CACHE_HOME", ".cache")
}
pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or("/tmp".into())
}
fn base(var: &str, sub: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or(home().join(sub)).join("mehtube")
}

pub fn clock(s: u32) -> String {
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn text(v: &Value) -> String {
    for k in ["simpleText", "content"] {
        if let Some(s) = v[k].as_str() {
            return s.to_string();
        }
    }
    v["runs"].as_array().map_or(String::new(), |r| {
        r.iter().filter_map(|x| x["text"].as_str()).collect()
    })
}

/// Visit every wanted key in page order. YouTube moves its boxes around often,
/// so looking anywhere survives better than fixed paths.
fn walk<'a>(v: &'a Value, keys: &[&str], f: &mut dyn FnMut(&'a str, &'a Value)) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                if keys.contains(&k.as_str()) {
                    f(k, x)
                } else {
                    walk(x, keys, f)
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| walk(x, keys, f)),
        _ => {}
    }
}

fn join(parts: &[String]) -> String {
    parts.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

pub fn parse_videos(data: &Value) -> (Vec<Video>, Option<String>) {
    let (mut out, mut token): (Vec<Video>, Option<String>) = (vec![], None);
    walk(data, &["videoRenderer", "lockupViewModel", "continuationCommand"], &mut |k, v| {
        if k == "continuationCommand" {
            token = v["token"].as_str().map(String::from).or(token.take());
            return;
        }
        let item = if k == "videoRenderer" {
            let live = v["badges"].to_string().contains("LIVE");
            let len = text(&v["lengthText"]);
            let channel = if v["ownerText"].is_null() { &v["longBylineText"] } else { &v["ownerText"] };
            Video {
                id: v["videoId"].as_str().unwrap_or("").into(),
                title: text(&v["title"]),
                channel: text(channel),
                len: if len.is_empty() && live { "LIVE".into() } else { len },
                info: join(&[text(&v["shortViewCountText"]), text(&v["publishedTimeText"])]),
                pos: 0,
            }
        } else {
            if v["contentType"] != "LOCKUP_CONTENT_TYPE_VIDEO" {
                return;
            }
            let meta = &v["metadata"]["lockupMetadataViewModel"];
            let (mut parts, mut len) = (vec![], String::new());
            walk(meta, &["metadataParts"], &mut |_, ps| {
                parts.extend(ps.as_array().into_iter().flatten().map(|p| text(&p["text"])))
            });
            walk(&v["contentImage"], &["thumbnailBadgeViewModel"], &mut |_, b| {
                if len.is_empty() {
                    len = b["text"].as_str().unwrap_or("").into()
                }
            });
            Video {
                id: v["contentId"].as_str().unwrap_or("").into(),
                title: text(&meta["title"]),
                channel: parts.first().cloned().unwrap_or_default(),
                len,
                info: join(parts.get(1..parts.len().min(3)).unwrap_or(&[])),
                pos: 0,
            }
        };
        if ok_id(&item.id) && !out.iter().any(|o| o.id == item.id) {
            out.push(item);
        }
    });
    (out, token)
}

/// Ids become file names and command arguments, so accept nothing unexpected.
pub fn ok_id(s: &str) -> bool {
    s.len() == 11 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub fn video_id(s: &str) -> Option<String> {
    for key in ["v=", "youtu.be/", "/shorts/", "/live/", "/embed/"] {
        if let Some(i) = s.find(key) {
            let id: String = s[i + key.len()..].chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if ok_id(&id) && (key != "v=" || s.contains("youtu")) {
                return Some(id);
            }
        }
    }
    None
}

/// H.264 picture at or under the wanted height, plus AAC sound.
pub fn pick(f: &[Format], height: u32) -> (Option<&Format>, Option<&Format>) {
    let audio = f.iter().filter(|x| x.audio && !x.video)
        .min_by_key(|x| (!x.original, x.rate.abs_diff(128_000)))
        .or(f.iter().find(|x| x.audio && x.muxed));
    let size = |x: &&Format| (x.h > height, x.h.abs_diff(height), x.fps > 30, x.muxed, x.rate);
    (f.iter().filter(|x| x.video && x.h > 0).min_by_key(size), audio)
}

pub struct YouTube {
    http: Client,
    visitor: Option<String>,
    player_id: u64,
    player: Value,
    cache: HashMap<String, (Instant, Links)>,
    hl: String,
    gl: String,
}

impl YouTube {
    pub fn new() -> Self {
        let lang = ["LC_ALL", "LC_MESSAGES", "LANG"].iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
        let l = lang.as_bytes();
        let good = l.len() >= 5 && l[2] == b'_' && lang.is_ascii();
        let (hl, gl) = if good { (&lang[..2], &lang[3..5]) } else { ("en", "US") };
        let mut y = YouTube {
            http: Client::default(), visitor: None, player_id: 101,
            player: json!({"clientName": "VISIONOS", "clientVersion": "1.02",
                "deviceMake": "Apple", "deviceModel": "RealityDevice17,1",
                "osName": "visionOS", "osVersion": "26.5.23O471",
                "userAgent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"}),
            cache: HashMap::new(), hl: hl.into(), gl: gl.into(),
        };
        y.load_client();
        y
    }

    /// An update leaves fresher player details here.
    fn load_client(&mut self) {
        let v = std::fs::read(data_dir().join("client.json")).ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if let Some(v) = v {
            if let (Some(id), true) = (v["id"].as_u64(), v["client"]["clientVersion"].is_string()) {
                self.player_id = id;
                self.player = v["client"].clone();
            }
        }
    }

    fn call(&mut self, ep: &str, id: u64, client: &Value, mut query: Value) -> Result<Value, String> {
        let mut ctx = client.clone();
        ctx["hl"] = json!(self.hl);
        ctx["gl"] = json!(self.gl);
        let ua = client["userAgent"].as_str().unwrap_or(UA).to_string();
        let ver = client["clientVersion"].as_str().unwrap_or("").to_string();
        let id = id.to_string();
        let visitor = self.visitor.clone().unwrap_or_default();
        let mut h = vec![("Content-Type", "application/json"), ("Origin", "https://www.youtube.com"),
            ("User-Agent", &ua), ("X-YouTube-Client-Name", &id), ("X-YouTube-Client-Version", &ver)];
        if !visitor.is_empty() {
            ctx["visitorData"] = json!(visitor);
            h.push(("X-Goog-Visitor-Id", &visitor));
        }
        query["context"] = json!({"client": ctx});
        let url = format!("https://www.youtube.com/youtubei/v1/{ep}?prettyPrint=false");
        let (status, body) = self.http.fetch("POST", &url, &h, query.to_string().as_bytes())?;
        if status != 200 {
            return Err(format!("YouTube answered with error {status}"));
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| "YouTube sent something odd")?;
        if self.visitor.is_none() {
            self.visitor = v["responseContext"]["visitorData"].as_str().map(String::from);
        }
        Ok(v)
    }

    pub fn search(&mut self, q: &str, token: Option<&str>) -> Result<(Vec<Video>, Option<String>), String> {
        let query = match token {
            Some(t) => json!({"continuation": t}),
            None => json!({"query": q, "params": "EgIQAfABAQ=="}),
        };
        let web = json!({"clientName": "WEB", "clientVersion": "2.20260708.00.00"});
        Ok(parse_videos(&self.call("search", 1, &web, query)?))
    }

    pub fn cached(&self, id: &str) -> Option<Links> {
        self.cache.get(id).filter(|c| c.0.elapsed() < Duration::from_secs(3 * 3600)).map(|c| c.1.clone())
    }

    fn remember(&mut self, l: Links) -> Links {
        if self.cache.len() >= 20 {
            if let Some(k) = self.cache.iter().min_by_key(|(_, v)| v.0).map(|(k, _)| k.clone()) {
                self.cache.remove(&k);
            }
        }
        self.cache.insert(l.id.clone(), (Instant::now(), l.clone()));
        l
    }

    pub fn links(&mut self, id: &str) -> Result<Links, String> {
        if let Some(l) = self.cached(id) {
            return Ok(l);
        }
        let (cid, client) = (self.player_id, self.player.clone());
        let v = self.call("player", cid, &client, json!({
            "videoId": id, "contentCheckOk": true, "racyCheckOk": true,
            "playbackContext": {"contentPlaybackContext": {"html5Preference": "HTML5_PREF_WANTS"}}}))?;
        let mut formats = vec![];
        for k in ["formats", "adaptiveFormats"] {
            for f in v["streamingData"][k].as_array().into_iter().flatten() {
                let (Some(url), Some(mime)) = (f["url"].as_str(), f["mimeType"].as_str()) else { continue };
                let (video, audio) = (mime.contains("avc1"), mime.contains("mp4a"));
                if video || audio {
                    formats.push(Format {
                        h: f["height"].as_u64().unwrap_or(0) as u32,
                        fps: f["fps"].as_u64().unwrap_or(0) as u32,
                        video, audio, muxed: video && audio,
                        rate: f["bitrate"].as_u64().unwrap_or(0) as u32,
                        url: url.into(),
                        original: f["audioTrack"]["audioIsDefault"].as_bool().unwrap_or(true),
                    });
                }
            }
        }
        if pick(&formats, 360).1.is_none() {
            return Err(v["playabilityStatus"]["reason"].as_str()
                .unwrap_or("YouTube gave no playable video").into());
        }
        let d = &v["videoDetails"];
        Ok(self.remember(Links {
            id: id.into(),
            title: d["title"].as_str().unwrap_or("").into(),
            channel: d["author"].as_str().unwrap_or("").into(),
            dur: d["lengthSeconds"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
            tracks: self.tracks(&v["captions"]["playerCaptionsTracklistRenderer"]),
            formats, backup: false,
            ua: client["userAgent"].as_str().unwrap_or(UA).into(),
        }))
    }

    fn sort_tracks(&self, t: &mut [Track]) {
        let same = |k: &str, l: &str| k.split('-').next() == Some(l);
        t.sort_by_key(|t| (!same(&t.key, &self.hl), !same(&t.key, "en"), t.auto, t.name.clone()));
    }

    fn tracks(&self, r: &Value) -> Vec<Track> {
        let mut out = vec![];
        let mut source: Option<(bool, String)> = None; // the best one to translate from
        for t in r["captionTracks"].as_array().into_iter().flatten() {
            let (Some(url), Some(lang)) = (t["baseUrl"].as_str(), t["languageCode"].as_str()) else { continue };
            let url = if url.starts_with('/') { format!("https://www.youtube.com{url}") } else { url.to_string() };
            let auto = t["kind"] == "asr";
            if t["isTranslatable"] == true && source.as_ref().is_none_or(|s| s.0 && !auto) {
                source = Some((auto, url.clone()));
            }
            let name = text(&t["name"]);
            out.push(Track { key: lang.into(), name: if name.is_empty() { lang.into() } else { name }, auto, url });
        }
        self.sort_tracks(&mut out);
        let have = out.iter().any(|t| t.key.split('-').next() == Some(&self.hl));
        if let (false, Some((auto, url))) = (have, source) {
            let name = r["translationLanguages"].as_array().into_iter().flatten()
                .find(|l| l["languageCode"] == self.hl.as_str()).map(|l| text(&l["languageName"]));
            if let Some(name) = name {
                out.insert(0, Track { key: format!("t:{}", self.hl), name: format!("{name}, translated"), auto,
                                      url: format!("{url}&tlang={}", self.hl) });
            }
        }
        out
    }

    pub fn cues(&mut self, t: &Track) -> Result<Vec<Cue>, String> {
        let mut url = t.url.clone();
        if !url.contains("fmt=json3") {
            url += "&fmt=json3";
        }
        let ua = self.player["userAgent"].as_str().unwrap_or(UA).to_string();
        let (status, body) = self.http.fetch("GET", &url, &[("User-Agent", &ua)], b"")?;
        if status == 429 {
            return Err("YouTube wants a break before giving more subtitles. Try again later.".into());
        }
        let cues = serde_json::from_slice::<Value>(&body).map(|v| parse_cues(&v, t.auto)).unwrap_or_default();
        if status != 200 || cues.is_empty() {
            return Err("YouTube didn't hand over these subtitles".into());
        }
        Ok(cues)
    }

    /// The slow way, for the few videos the direct way can't get. yt-dlp only runs
    /// for this moment and gives all its memory back.
    pub fn links_backup(&mut self, id: &str) -> Result<Links, String> {
        let tool = data_dir().join("yt-dlp");
        if !tool.exists() {
            return Err("This one needs the backup. Pick More, then Get the backup.".into());
        }
        let mut c = Command::new("python3");
        c.arg(&tool).args(["-J", "--no-warnings", "--no-playlist", "--ignore-config"]);
        for (name, exe) in [("quickjs", "/usr/bin/qjs"), ("node", "/usr/bin/node")] {
            if std::path::Path::new(exe).exists() {
                c.arg("--js-runtimes").arg(format!("{name}:{exe}"));
            }
        }
        let o = c.args(["--", id]).output().map_err(|_| "python3 is missing, the backup needs it")?;
        if !o.status.success() {
            let e = String::from_utf8_lossy(&o.stderr);
            let last = e.lines().last().unwrap_or("yt-dlp failed");
            return Err(last.trim_start_matches("ERROR: ").chars().take(140).collect());
        }
        let v: Value = serde_json::from_slice(&o.stdout).map_err(|_| "yt-dlp sent something odd")?;
        let mut ua = UA.to_string();
        let mut formats = vec![];
        for f in v["formats"].as_array().into_iter().flatten() {
            let Some(url) = f["url"].as_str().filter(|_| f["protocol"] == "https" || f["protocol"] == "http")
                else { continue };
            let (vc, ac) = (f["vcodec"].as_str().unwrap_or("none"), f["acodec"].as_str().unwrap_or("none"));
            let (video, audio) = (vc.starts_with("avc1"), ac.starts_with("mp4a"));
            if (!video && vc != "none") || !(video || audio) {
                continue;
            }
            if let Some(u) = f["http_headers"]["User-Agent"].as_str() {
                ua = u.into();
            }
            formats.push(Format {
                h: f["height"].as_u64().unwrap_or(0) as u32,
                fps: f["fps"].as_f64().unwrap_or(0.0) as u32,
                video, audio, muxed: video && audio,
                rate: (f["tbr"].as_f64().unwrap_or(0.0) * 1000.0) as u32,
                url: url.into(),
                original: f["language_preference"].as_i64().unwrap_or(0) >= 0,
            });
        }
        if pick(&formats, 360).1.is_none() {
            return Err("No version of this video suits this computer".into());
        }
        let mut tracks = vec![];
        for (lang, l) in v["subtitles"].as_object().into_iter().flatten() {
            let f = l.as_array().into_iter().flatten().find(|f| f["ext"] == "json3");
            if let Some(url) = f.and_then(|f| f["url"].as_str()) {
                let name = f.and_then(|f| f["name"].as_str()).unwrap_or(lang);
                tracks.push(Track { key: lang.clone(), name: name.into(), auto: false, url: url.into() });
            }
        }
        self.sort_tracks(&mut tracks);
        Ok(self.remember(Links {
            id: id.into(), title: v["title"].as_str().unwrap_or("").into(),
            channel: v["channel"].as_str().unwrap_or("").into(),
            dur: v["duration"].as_f64().unwrap_or(0.0) as u32, formats, ua, backup: true, tracks,
        }))
    }

    /// Download yt-dlp and copy the current player details out of it.
    pub fn update(&mut self) -> Result<String, String> {
        let (dir, mut c) = (data_dir(), Client::default());
        let (status, body) = c.fetch("GET", YTDLP_URL, &[("User-Agent", UA)], b"")?;
        if status != 200 || body.len() < 500_000 {
            return Err(format!("The download failed (error {status})"));
        }
        let _ = std::fs::create_dir_all(&dir);
        let tmp = dir.join("yt-dlp.new");
        std::fs::write(&tmp, &body).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join("yt-dlp")).map_err(|e| e.to_string())?;
        drop(body);
        let code = "import sys,json;sys.path.insert(0,sys.argv[1]);\
            from yt_dlp.extractor.youtube import YoutubeIE;\
            from yt_dlp.extractor.youtube._base import INNERTUBE_CLIENTS as C;\
            n=YoutubeIE._DEFAULT_JSLESS_CLIENTS[0];c=C[n];\
            print(json.dumps({'id':c['INNERTUBE_CONTEXT_CLIENT_NAME'],'client':c['INNERTUBE_CONTEXT']['client']}))";
        let o = Command::new("python3").args(["-c", code]).arg(dir.join("yt-dlp")).output();
        match o {
            Ok(o) if o.status.success() => {
                let s = String::from_utf8_lossy(&o.stdout);
                let _ = std::fs::write(dir.join("client.json"), s.lines().last().unwrap_or(""));
                self.load_client();
                self.cache.clear();
                Ok("Up to date. Try the video again.".into())
            }
            Ok(_) => Ok("The backup is updated.".into()),
            Err(_) => Err("Downloaded, but python3 is missing and the backup needs it.".into()),
        }
    }
}
