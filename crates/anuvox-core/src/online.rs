//! Films from the internet (M4): what a link is, where its sound and subtitles are, and why
//! it cannot be played when it cannot. yt-dlp does the work, as a program the settings name;
//! nothing here knows a site except by what yt-dlp says.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Addresses have a scheme such as `https://`; everything else is a file.
pub fn is_link(source: &str) -> bool {
    source.split_once("://").is_some_and(|(scheme, _)| scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)))
}

/// The film behind a YouTube address, which comes in many shapes: `youtu.be/ID`,
/// `watch?v=ID&t=30`, `shorts/ID`, `embed/ID`, `live/ID`.
fn youtube_id(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
    let id = |s: &str| s.split(['?', '&', '#', '/']).next().filter(|i| i.len() == 11 && i.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).map(String::from);
    match host {
        "youtu.be" => id(path),
        "youtube.com" | "youtube-nocookie.com" => {
            for prefix in ["shorts/", "embed/", "live/", "v/"] {
                if let Some(p) = path.strip_prefix(prefix) {
                    return id(p);
                }
            }
            let query = path.split_once('?')?.1;
            query.split(['&', '#']).find_map(|kv| kv.strip_prefix("v=")).and_then(id)
        }
        _ => None,
    }
}

/// The identity of a link's film, the same for every address of it as far as that can be
/// told from the address: the dubs of a film are found by it.
pub fn key(url: &str) -> String {
    if let Some(id) = youtube_id(url) {
        return format!("youtube:{id}");
    }
    // Without the part for the page itself, and without what only tells where a click came from.
    let url = url.split('#').next().unwrap_or(url).trim();
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let kept: Vec<&str> = query.split('&').filter(|kv| !kv.is_empty() && !["utm_", "fbclid", "gclid", "si="].iter().any(|p| kv.starts_with(p))).collect();
    if kept.is_empty() { format!("url:{base}") } else { format!("url:{base}?{}", kept.join("&")) }
}

/// The name of a link's files in a folder: its key, as a file name may be written.
pub fn file_stem(key: &str) -> String {
    key.chars().map(|c| if c.is_ascii_alphanumeric() || "-_".contains(c) { c } else { '-' }).take(120).collect()
}

/// What yt-dlp knows of a link.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Online {
    pub key: String,
    pub title: String,
    /// Zero for a live stream.
    pub seconds: f64,
    pub live: bool,
    /// Heights of the pictures there are, from small to large.
    pub heights: Vec<u32>,
    /// Address of the sound alone, and the kind of file it is. It stops working after some hours.
    pub sound: Option<(String, String)>,
    /// Languages of subtitles made by people. Those a machine made are left out.
    pub subtitles: Vec<String>,
    /// Protected, so that nothing can play it.
    pub drm: bool,
    /// Nothing to play was found there.
    pub empty: bool,
    /// The language spoken in it, as the site says.
    #[serde(default)]
    pub language: Option<String>,
    /// Where the subtitles people made are: language, address, kind of file.
    #[serde(default)]
    pub subtitle_files: Vec<(String, String, String)>,
    /// The browser yt-dlp says it is, which the site wants to see again for the sound.
    #[serde(default)]
    pub agent: Option<String>,
    /// The sound comes alone, without the picture: worth fetching. Otherwise fetching it would
    /// mean fetching the whole film, and it is only read from the site where needed.
    #[serde(default)]
    pub sound_alone: bool,
    /// The sound is a plain file on the site, which can be read from the middle exactly. A
    /// stream in parts (HLS, DASH) lands seconds off; it is fetched first.
    #[serde(default)]
    pub sound_seekable: bool,
}

/// Reads yt-dlp's answer, as `-J` gives it.
pub fn read(url: &str, j: &serde_json::Value) -> Online {
    let formats = j["formats"].as_array().cloned().unwrap_or_default();
    let mut heights: Vec<u32> = formats.iter().filter_map(|f| f["height"].as_u64()).map(|h| h as u32).collect();
    heights.sort_unstable();
    heights.dedup();
    let sound = j["url"].as_str().map(|u| (u.to_string(), j["ext"].as_str().unwrap_or("webm").to_string()));
    let mut subtitles: Vec<String> = j["subtitles"].as_object().map(|s| s.keys().filter(|k| *k != "live_chat").cloned().collect()).unwrap_or_default();
    subtitles.sort();
    let subtitle_files = subtitles
        .iter()
        .filter_map(|l| {
            let kinds = j["subtitles"][l].as_array()?;
            let pick = ["vtt", "srt"].iter().find_map(|e| kinds.iter().find(|k| k["ext"] == *e)).or(kinds.first())?;
            Some((l.clone(), pick["url"].as_str()?.to_string(), pick["ext"].as_str().unwrap_or("vtt").to_string()))
        })
        .collect();
    let drm = j["_has_drm"].as_bool().unwrap_or(false) || formats.iter().any(|f| f["has_drm"].as_bool() == Some(true));
    Online {
        key: key(url),
        title: j["title"].as_str().unwrap_or_default().to_string(),
        seconds: j["duration"].as_f64().unwrap_or(0.0),
        live: j["is_live"].as_bool() == Some(true) || j["live_status"].as_str() == Some("is_live"),
        heights,
        empty: formats.is_empty() && sound.is_none(),
        language: j["language"].as_str().filter(|l| !l.is_empty()).map(String::from),
        agent: j["http_headers"]["User-Agent"].as_str().map(String::from),
        sound_alone: j["vcodec"].as_str() == Some("none"),
        sound_seekable: matches!(j["protocol"].as_str(), Some("http" | "https")),
        subtitle_files,
        sound,
        subtitles,
        drm,
    }
}

/// Why a link cannot be played, in plain words, followed by yt-dlp's own sentence.
pub fn explain(said: &str) -> String {
    let line = said.lines().rev().find(|l| l.starts_with("ERROR:")).or_else(|| said.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or_default();
    let sentence = line.trim_start_matches("ERROR:").trim();
    let lower = sentence.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    let why = if has(&["unsupported url"]) {
        "this site is not one that Anuvox can play from"
    } else if has(&["drm"]) {
        "the site protects this film (DRM), so no player but its own may show it"
    } else if has(&["private video", "sign in", "log in", "login", "members-only", "member", "confirm your age", "age-restricted", "premium"]) {
        "the site wants someone logged in to show it"
    } else if has(&["in your country", "your location", "geo-restrict", "geo restrict", "region"]) {
        "the site does not show it in this country"
    } else if has(&["429", "too many requests"]) {
        "the site asks to wait a while: too many requests came from here"
    } else if has(&["403", "forbidden"]) {
        "the site refused to give it. A newer yt-dlp often helps"
    } else if has(&["unable to download webpage", "failed to resolve", "timed out", "connection", "network is unreachable", "name or service not known"]) {
        "the site cannot be reached. Is the computer online?"
    } else if has(&["unavailable", "removed", "not found", "404", "does not exist"]) {
        "the video is not there any more, or never was"
    } else {
        "yt-dlp could not get it. A newer yt-dlp often helps"
    };
    if sentence.is_empty() { why.to_string() } else { format!("{why} ({sentence})") }
}

/// The sentence for a link that resolved but has nothing that can be played.
pub fn unplayable(o: &Online) -> Option<String> {
    if o.drm {
        Some(explain("ERROR: DRM"))
    } else if o.empty {
        Some("nothing to play was found at this address. Sites that sell films usually protect them (DRM)".into())
    } else {
        None
    }
}

/// Runs yt-dlp. A failure is put in plain words.
fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let name = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd.stdin(Stdio::null()).output().with_context(|| format!("cannot start {name}. Is yt-dlp installed?"))?;
    if !out.status.success() {
        bail!("{}", explain(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(out.stdout)
}

/// What yt-dlp is asked to fetch as the sound of a film: the sound alone, over plain HTTP where
/// it can, since parts of it are read from the middle.
pub const SOUND: &str = "bestaudio[protocol^=http][protocol!*=m3u8]/bestaudio/best[ext=mp4]/best";

/// How long a site that asks to wait ("429 Too Many Requests") is given before subtitles are
/// asked for again. Each is asked again once; the pause comes once for all.
const SUBTITLES_AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// Fetches subtitles in these languages, in this order, into a folder, as `stem.LANG.EXT`,
/// where they are found as the film's subtitles: straight from their addresses, one at a time,
/// since a site that is asked much at once asks to wait. Such a one is asked again once, after a
/// pause. A file that is there is not fetched again. A failure is no reason to stop; it is told.
pub fn fetch_subtitle_files(files: &[(String, String, String)], languages: &[&str], folder: &Path, stem: &str) -> Vec<String> {
    fetch_subtitles_pausing(files, languages, folder, stem, SUBTITLES_AGAIN_AFTER)
}

fn fetch_subtitles_pausing(files: &[(String, String, String)], languages: &[&str], folder: &Path, stem: &str, pause: std::time::Duration) -> Vec<String> {
    let once = |address: &str, ext: &str, tmp: &Path| {
        crate::start::program("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-rw_timeout", "20000000", "-i", address, "-c", "copy", "-f", if ext == "srt" { "srt" } else { "webvtt" }])
            .arg(tmp)
            .stdin(Stdio::null())
            .output()
    };
    let (mut failed, mut paused) = (Vec::new(), false);
    for want in languages {
        let Some((lang, address, ext)) = files.iter().find(|(l, ..)| crate::lang::same(want, l)) else { continue };
        let to = folder.join(format!("{stem}.{lang}.{ext}"));
        if to.is_file() {
            continue;
        }
        let tmp = folder.join(format!("{stem}.{lang}.part"));
        let mut got = once(address, ext, &tmp);
        if got.as_ref().is_ok_and(|out| !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("429")) {
            tracing::info!("the site asks to wait before giving the {lang} subtitles; they are asked for again");
            if !std::mem::replace(&mut paused, true) {
                std::thread::sleep(pause);
            }
            got = once(address, ext, &tmp);
        }
        match got {
            Ok(out) if out.status.success() && std::fs::rename(&tmp, &to).is_ok() => {}
            Ok(out) => failed.push(format!("{lang}: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or_default())),
            Err(e) => failed.push(format!("{lang}: {e}")),
        }
    }
    failed
}

/// How many formats are tried, one after another, when a site refuses the one chosen. yt-dlp
/// goes to the next choice only when one is missing, never when a site refuses to give it; a
/// site sometimes refuses one format of a film and gives the others.
pub const TRIES: usize = 6;

/// A choice of formats, as yt-dlp's `-f` takes it, that leaves these out: every format it names
/// is told so. The ids are quoted: unquoted, yt-dlp compares an id that is a number as a number,
/// and an id is text, so nothing would be left out.
pub fn without(choice: &str, refused: &[String]) -> String {
    let filters: String = refused.iter().map(|id| if id.contains('\'') { format!("[format_id!=\"{id}\"]") } else { format!("[format_id!='{id}']") }).collect();
    if filters.is_empty() {
        return choice.to_string();
    }
    choice.split('/').map(|one| one.split('+').map(|part| format!("{part}{filters}")).collect::<Vec<_>>().join("+")).collect::<Vec<_>>().join("/")
}

/// The formats yt-dlp chose, from its `-J` answer: the picture and the sound when they come
/// apart, or the one there is.
pub fn chosen(j: &serde_json::Value) -> Vec<String> {
    match j["requested_formats"].as_array() {
        Some(parts) => parts.iter().filter_map(|f| f["format_id"].as_str().map(String::from)).collect(),
        None => j["format_id"].as_str().map(|id| vec![id.to_string()]).unwrap_or_default(),
    }
}

/// After a fetch of the sound failed: the format the site refused. None when the fetch did not
/// get as far as a format, or failed for a reason that is not the format's: the site cannot be
/// reached, or asks to wait.
pub fn refused(printed: &str, said: &str) -> Option<String> {
    let id = printed.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let why = explain(said);
    (!why.starts_with("the site cannot be reached") && !why.starts_with("the site asks to wait")).then(|| id.to_string())
}

/// Removes what a stopped fetch left of a format, so that the fetch of another one does not go
/// on from it.
pub fn forget_part(to: &Path) {
    let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else { return };
    let (part, state) = (format!("{}.part", name.to_string_lossy()), format!("{}.ytdl", name.to_string_lossy()));
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with(&part) || n == state {
            std::fs::remove_file(e.path()).ok();
        }
    }
}

/// Anuvox's own copy of yt-dlp, kept current, in its `bin` folder.
pub fn own_copy(dirs: &crate::config::Dirs) -> PathBuf {
    dirs.data.join("bin").join("yt-dlp").with_extension(std::env::consts::EXE_EXTENSION)
}

/// yt-dlp as it is to be run: Anuvox's own copy if there is one, else the system's, with a
/// JavaScript program where one is installed (YouTube asks for one).
pub fn ytdlp(dirs: &crate::config::Dirs, config: &crate::config::Config) -> Ytdlp {
    let own = own_copy(dirs);
    let found = |name: &str| crate::config::program(Path::new(name)).is_ok();
    if own.is_file() {
        // Its releases bring the scripts that answer YouTube's questions; they need a JavaScript
        // program, and yt-dlp looks only for deno by itself. Without the scripts, naming one
        // makes the answers worse.
        let options = if !found("deno") && found("node") { vec!["--js-runtimes".into(), "node".into()] } else { vec![] };
        return Ytdlp { program: own, options };
    }
    Ytdlp { program: crate::config::program(&config.online.ytdlp).unwrap_or_else(|_| config.online.ytdlp.clone()), options: vec![] }
}

/// How often Anuvox's own yt-dlp asks whether there is a newer one.
const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// The name of yt-dlp's release for this computer.
fn release_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("yt-dlp_linux"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("windows", _) => Some("yt-dlp.exe"),
        ("macos", _) => Some("yt-dlp_macos"),
        _ => None,
    }
}

/// The SHA-256 of a release, from the list of checksums that comes with it.
fn checksum_of(list: &str, name: &str) -> Option<String> {
    list.lines().find_map(|l| {
        let (sum, file) = l.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| sum.trim().to_lowercase())
    })
}

fn sha256(file: &Path) -> Result<String> {
    use sha2::Digest;
    let bytes = std::fs::read(file)?;
    Ok(sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

/// Keeps Anuvox's own copy of yt-dlp current (FR-SRC-006): fetches it the first time from
/// the address in the settings, checked against the checksums published with it, and asks it
/// once a day to update itself. A copy that does not run is never put in place; the one before
/// is kept as `yt-dlp.old`. Says what it did.
pub fn keep_current(dirs: &crate::config::Dirs, config: &crate::config::Config) -> Result<String> {
    if !config.online.keep_current {
        return Ok("not kept current, as the settings say".into());
    }
    let own = own_copy(dirs);
    let checked = own.with_extension("checked");
    let fresh = std::fs::metadata(&checked).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() < CHECK_EVERY);
    if own.is_file() && fresh {
        return Ok("checked within the last day".into());
    }
    let dir = own.parent().context("no folder for programs")?.to_path_buf();
    std::fs::create_dir_all(&dir)?;
    let said = if own.is_file() {
        let out = crate::start::program(&own).arg("-U").stdin(Stdio::null()).output().context("cannot start Anuvox's yt-dlp")?;
        let text = String::from_utf8_lossy(&out.stdout).lines().last().unwrap_or_default().to_string();
        if !out.status.success() {
            bail!("yt-dlp could not update itself: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        text
    } else {
        let name = release_name().context("yt-dlp has no release for this kind of computer")?;
        let base = config.online.releases.trim_end_matches('/');
        let new = dir.join(format!("{name}.new"));
        let sums = dir.join("yt-dlp.sums");
        let fetch = |from: String, to: &Path| -> Result<()> {
            let out = crate::start::program("curl").args(["-fsSL", "--max-time", "300", "-o"]).arg(to).arg(&from).stdin(Stdio::null()).output().context("cannot start curl")?;
            if !out.status.success() {
                bail!("{from} could not be fetched: {}", String::from_utf8_lossy(&out.stderr).trim());
            }
            Ok(())
        };
        fetch(format!("{base}/SHA2-256SUMS"), &sums)?;
        fetch(format!("{base}/{name}"), &new)?;
        let want = checksum_of(&std::fs::read_to_string(&sums)?, name).context("the release lists no checksum for it")?;
        std::fs::remove_file(&sums).ok();
        if sha256(&new)? != want {
            std::fs::remove_file(&new).ok();
            bail!("the fetched yt-dlp is not the one its makers published; it was thrown away");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
        }
        let version = crate::start::program(&new).arg("--version").stdin(Stdio::null()).output();
        let Some(version) = version.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()) else {
            std::fs::remove_file(&new).ok();
            bail!("the fetched yt-dlp does not run here; it was thrown away");
        };
        if own.is_file() {
            std::fs::rename(&own, own.with_extension("old"))?;
        }
        std::fs::rename(&new, &own)?;
        format!("yt-dlp {version} fetched")
    };
    std::fs::write(&checked, b"")?;
    Ok(said)
}

/// How yt-dlp is run: the program, and what it is told every time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ytdlp {
    pub program: PathBuf,
    pub options: Vec<String>,
}

impl Ytdlp {
    fn command(&self) -> Command {
        let mut c = crate::start::program(&self.program);
        c.args(["--no-playlist", "--no-warnings", "--ignore-config"]).args(&self.options);
        c
    }

    /// Asks what a link is. Takes a few seconds.
    pub fn resolve(&self, url: &str) -> Result<Online> {
        self.resolve_keeping(url, None)
    }

    /// Asks what a link is, and keeps the site's answer in `keep` (see `said_file`), so that
    /// fetching its sound need not ask again.
    pub fn resolve_keeping(&self, url: &str, keep: Option<&Path>) -> Result<Online> {
        let out = run(self.command().args(["-J", "-f", SOUND, "--", url]))?;
        let j: serde_json::Value = serde_json::from_slice(&out).context("yt-dlp gave an answer that cannot be read")?;
        if let Some(keep) = keep {
            // Only time is lost if it cannot be kept.
            let tmp = keep.with_extension("part");
            let kept = keep.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(&tmp, &out).is_ok() && std::fs::rename(&tmp, keep).is_ok();
            if !kept {
                tracing::debug!("what the site said about {url} could not be kept");
            }
        }
        Ok(read(url, &j))
    }

    /// Fetches subtitles in these languages into a folder, as `stem.LANG.EXT`, where they are
    /// found as the film's subtitles. See `fetch_subtitle_files`.
    pub fn fetch_subtitles(o: &Online, languages: &[&str], folder: &Path, stem: &str) -> Vec<String> {
        fetch_subtitle_files(&o.subtitle_files, languages, folder, stem)
    }

    /// The command that fetches the sound of a link into `to`, leaving out formats the site
    /// refused. yt-dlp writes `to.part` and renames it when it is complete, so a file that is
    /// there is whole. A stopped fetch begins again: what it left may be of another format than
    /// the one chosen now, and going on from it would join two. It prints the id of the format
    /// before fetching it, so that a refused one is known (see `refused`). With `said`, what the
    /// site said before is used instead of asking it again.
    pub fn fetch_sound(&self, url: &str, to: &Path, refused: &[String], said: Option<&Path>) -> Command {
        let mut c = self.command();
        c.args(["-q", "--no-continue", "--print", "before_dl:%(format_id)s", "--no-simulate", "-f", &without(SOUND, refused), "-o"]).arg(to);
        match said {
            Some(said) => c.arg("--load-info-json").arg(said),
            None => c.args(["--", url]),
        };
        c
    }

    /// Fetches the sound of a link into `to`, here and now, trying another format where the
    /// site refuses one.
    pub fn fetch_sound_now(&self, url: &str, to: &Path, said: &Path) -> Result<()> {
        let mut tries = SoundTries::new(url, to, said);
        while let Some(mut c) = tries.next(self) {
            let out = c.stdin(Stdio::null()).output().context("cannot start yt-dlp")?;
            if tries.ended(&out)? {
                return Ok(());
            }
        }
        Err(tries.gave_up())
    }
}

/// Where what a site said about a link is kept while its sound is fetched.
pub fn said_file(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{}.info.json", file_stem(key)))
}

/// How long what a site said is used: the addresses in it stop working after some hours.
pub const SAID_GOOD_FOR: std::time::Duration = std::time::Duration::from_secs(3600);

/// The tries of a fetch of sound. A format the site refuses is left out the next time. What the
/// site said when it was asked about the link is used again rather than asking it each time,
/// which saves seconds a try; refused twice that way, it is asked afresh, since the refusals
/// may belong to that answer.
pub struct SoundTries<'a> {
    url: &'a str,
    to: &'a Path,
    said: &'a Path,
    pub refused: Vec<String>,
    from_said: bool,
    refused_from_said: usize,
}

impl<'a> SoundTries<'a> {
    pub fn new(url: &'a str, to: &'a Path, said: &'a Path) -> Self {
        SoundTries { url, to, said, refused: vec![], from_said: false, refused_from_said: 0 }
    }

    /// The command of the next try, if another is worth it.
    pub fn next(&mut self, y: &Ytdlp) -> Option<Command> {
        if self.refused.len() >= TRIES {
            return None;
        }
        let fresh = std::fs::metadata(self.said).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < SAID_GOOD_FOR));
        self.from_said = fresh && self.refused_from_said < 2;
        Some(y.fetch_sound(self.url, self.to, &self.refused, self.from_said.then_some(self.said)))
    }

    /// What a try that has ended says: done, or worth another try.
    pub fn ended(&mut self, out: &std::process::Output) -> Result<bool> {
        if out.status.success() && self.to.is_file() {
            std::fs::remove_file(self.said).ok();
            return Ok(true);
        }
        let said = String::from_utf8_lossy(&out.stderr);
        let Some(id) = refused(&String::from_utf8_lossy(&out.stdout), &said) else { bail!("{}", explain(&said)) };
        tracing::info!("{}: the site refused its format {id}; another is tried", self.url);
        forget_part(self.to);
        self.refused_from_said += usize::from(self.from_said);
        self.refused.push(id);
        Ok(false)
    }

    pub fn gave_up(&self) -> anyhow::Error {
        anyhow::anyhow!("the site refused every format of its sound that was tried ({})", self.refused.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_film_has_one_key_by_any_address() {
        let id = "youtube:W1NtnGiXQVo";
        for url in [
            "https://www.youtube.com/watch?v=W1NtnGiXQVo",
            "https://youtu.be/W1NtnGiXQVo?t=30",
            "https://m.youtube.com/watch?feature=share&v=W1NtnGiXQVo&t=1m",
            "https://www.youtube.com/watch?v=W1NtnGiXQVo&list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG",
            "https://www.youtube.com/shorts/W1NtnGiXQVo",
            "https://www.youtube.com/embed/W1NtnGiXQVo?autoplay=1",
        ] {
            assert_eq!(key(url), id, "{url}");
        }
        assert_eq!(key("https://www.ted.com/talks/a_talk?utm_source=x&language=ja#t=10"), "url:https://www.ted.com/talks/a_talk?language=ja");
        assert_eq!(file_stem("url:https://a.b/c?d=1"), "url-https---a-b-c-d-1");
        assert!(is_link("https://x.y/z") && !is_link("C://films/a.mkv") && !is_link("film.mkv"));
    }

    #[test]
    fn reads_what_yt_dlp_says() {
        let j = serde_json::json!({
            "title": "A film", "duration": 1263.0, "url": "https://sound/1", "ext": "webm", "is_live": false,
            "formats": [{"height": 720}, {"height": 360}, {"height": 720}, {"vcodec": "none"}],
            "subtitles": {"ja": [{"ext": "vtt"}], "en": [{"ext": "vtt"}], "live_chat": []},
            "automatic_captions": {"bn": [{"ext": "vtt"}]}
        });
        let o = read("https://youtu.be/W1NtnGiXQVo", &j);
        assert_eq!(
            (o.key.as_str(), o.seconds, o.heights.as_slice(), o.subtitles.as_slice()),
            ("youtube:W1NtnGiXQVo", 1263.0, [360, 720].as_slice(), ["en", "ja"].map(String::from).as_slice())
        );
        assert_eq!((o.sound.clone(), o.language.clone()), (Some(("https://sound/1".into(), "webm".into())), None));
        assert!(!o.drm && !o.empty && unplayable(&o).is_none());
        // A page with nothing on it, as the address of a film on a site that sells them gives.
        let page = read("https://www.netflix.com/watch/1", &serde_json::json!({"title": "Watch Dark", "formats": []}));
        assert!(page.empty && unplayable(&page).unwrap().contains("DRM"));
    }

    #[test]
    fn leaves_out_formats_a_site_refused() {
        assert_eq!(without(SOUND, &[]), SOUND);
        let ids = ["251".to_string(), "it's".to_string()];
        assert_eq!(
            without("bestvideo[height<=?720]+bestaudio/worst", &ids),
            "bestvideo[height<=?720][format_id!='251'][format_id!=\"it's\"]+bestaudio[format_id!='251'][format_id!=\"it's\"]/worst[format_id!='251'][format_id!=\"it's\"]"
        );
        assert_eq!(chosen(&serde_json::json!({"format_id": "137+251", "requested_formats": [{"format_id": "137"}, {"format_id": "251"}]})), ["137", "251"]);
        assert_eq!(chosen(&serde_json::json!({"format_id": "18"})), ["18"]);
        let refusal = "ERROR: unable to download video data: HTTP Error 403: Forbidden";
        assert_eq!(refused("251\n", refusal).as_deref(), Some("251"));
        assert_eq!(refused("", refusal), None, "no format was chosen");
        assert_eq!(
            refused("251\n", "ERROR: [youtube] x: Unable to download webpage: <urlopen error [Errno -3] Temporary failure in name resolution> (caused by connection)"),
            None
        );
        assert!(explain(refusal).starts_with("the site refused"));
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("a.webm");
        for left in ["a.webm.part", "a.webm.part-Frag3", "a.webm.ytdl", "b.webm.part"] {
            std::fs::write(dir.path().join(left), "x").unwrap();
        }
        forget_part(&to);
        let mut there: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        there.sort();
        assert_eq!(there, ["b.webm.part"]);
    }

    #[test]
    fn a_stopped_fetch_is_not_joined_to_another() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("film.bin");
        std::fs::write(&film, vec![7u8; 5000]).unwrap();
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/stand-ins/yt-dlp");
        let y = Ytdlp { program, options: vec![] };
        let to = dir.path().join("sound.webm");
        // What a stopped fetch of another format left.
        std::fs::write(dir.path().join("sound.webm.part"), vec![1u8; 1200]).unwrap();
        y.fetch_sound_now(&format!("https://stand.in/watch?v=p&f={}", film.display()), &to, &dir.path().join("p.info.json")).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), std::fs::read(&film).unwrap());
    }

    #[test]
    fn refused_formats_are_tried_again_without_asking_the_site_each_time() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("film.bin");
        std::fs::write(&film, vec![7u8; 5000]).unwrap();
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/stand-ins/yt-dlp");
        let y = Ytdlp { program, options: vec![] };
        let asked = dir.path().join("asked");
        let pages = || std::fs::read_to_string(&asked).unwrap_or_default().lines().count();
        // A refusal: the site is asked once, when the link is resolved.
        let url = format!("https://stand.in/watch?v=q&f={}&refuse=251&asked={}", film.display(), asked.display());
        let (to, said) = (dir.path().join("q.webm"), said_file(dir.path(), "q"));
        y.resolve_keeping(&url, Some(&said)).unwrap();
        y.fetch_sound_now(&url, &to, &said).unwrap();
        assert_eq!((pages(), std::fs::read(&to).unwrap() == std::fs::read(&film).unwrap()), (1, true));
        assert!(!said.exists(), "what the site said is not kept once the sound is there");
        // Two refused from what it said: the site is asked afresh.
        std::fs::remove_file(&asked).unwrap();
        let url = format!("https://stand.in/watch?v=r&f={}&refuse=251,140&asked={}", film.display(), asked.display());
        let (to, said) = (dir.path().join("r.webm"), said_file(dir.path(), "r"));
        y.resolve_keeping(&url, Some(&said)).unwrap();
        y.fetch_sound_now(&url, &to, &said).unwrap();
        assert_eq!((pages(), to.is_file()), (2, true));
        // Nothing kept: the site is asked for each try.
        std::fs::remove_file(&asked).unwrap();
        let url = format!("https://stand.in/watch?v=s&f={}&refuse=251&asked={}", film.display(), asked.display());
        y.fetch_sound_now(&url, &dir.path().join("s.webm"), &said_file(dir.path(), "s")).unwrap();
        assert_eq!(pages(), 2);
    }

    #[test]
    fn subtitles_are_asked_again_once_when_the_site_asks_to_wait() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/ja.vtt", server.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                BufReader::new(&s).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).for_each(drop);
                let body = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nこんにちは\n";
                if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    write!(s, "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok();
                } else {
                    write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/vtt\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).ok();
                }
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let files = vec![("ja".to_string(), address, "vtt".to_string())];
        let failed = fetch_subtitles_pausing(&files, &["ja", "en"], dir.path(), "film", std::time::Duration::from_millis(100));
        assert!(failed.is_empty(), "{failed:?}");
        assert!(std::fs::read_to_string(dir.path().join("film.ja.vtt")).unwrap().contains("こんにちは"));
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn finds_the_checksum_of_a_release() {
        let list = "aa11  yt-dlp\nBB22 *yt-dlp_linux\ncc33  yt-dlp_linux.zip\n";
        assert_eq!((checksum_of(list, "yt-dlp_linux").as_deref(), checksum_of(list, "yt-dlp_macos")), (Some("bb22"), None));
    }

    #[test]
    fn says_why_in_plain_words() {
        // As yt-dlp 2026.12.06 said them.
        let cases = [
            ("ERROR: Unsupported URL: https://example.com/", "not one that Anuvox can play from"),
            ("ERROR: [youtube] aaaaaaaaaaa: This video is unavailable", "not there any more"),
            ("ERROR: [generic] video: Unable to download webpage: HTTPSConnection(host='nosuchhost.invalid', port=443): Failed to resolve", "cannot be reached"),
            ("ERROR: [youtube] x: Sign in to confirm your age. This video may be inappropriate for some users.", "logged in"),
            ("ERROR: [youtube] x: Private video. Sign in if you've been granted access to this video", "logged in"),
            ("ERROR: [x] y: The uploader has not made this video available in your country", "this country"),
            ("ERROR: [x] y: This video is DRM protected", "DRM"),
            ("ERROR: something new", "newer yt-dlp"),
        ];
        for (said, means) in cases {
            let e = explain(&format!("WARNING: noise\n{said}\n"));
            assert!(e.contains(means) && e.contains(said.trim_start_matches("ERROR:").trim()), "{said} -> {e}");
        }
    }
}
