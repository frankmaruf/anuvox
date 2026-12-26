//! Makes dubs while a film is watched. The work runs on a thread of its own, with its own
//! connection to the database, and ends with everything it started when the studio closes.

pub mod assistant;
pub mod engines;

use anuvox_core::{
    cache::Cache,
    captions,
    config::{self, ClaudeProfile, Config, Dirs},
    dubber::{Dubber, News, Wish},
    engine::{Audio, Hopeless, TranslateItem, Translator, UsedUp},
    lang::{self, Lang},
    media::Media,
    online,
    pieces::{self, Want},
    prepare::{Dub, Engines, Options},
    secrets::Secrets,
};
use anuvox_llm::{
    api_translator::ApiTranslator,
    claude_code::{Account, ClaudeTranslator},
};
use anyhow::{Result, anyhow, bail};
use async_trait::async_trait;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, SystemTime},
};
use tokio::sync::watch;

/// After a used-up plan. Asking earlier would only take from what the owner needs elsewhere.
const USED_UP: Duration = Duration::from_secs(15 * 60);
const LONGEST_WAIT: Duration = Duration::from_secs(30 * 60);

pub struct Studio {
    wish: Option<watch::Sender<Option<Wish>>>,
    news: Receiver<News>,
    thread: Option<JoinHandle<()>>,
}

impl Studio {
    /// Costs nothing until something is wished for.
    /// `secrets` gives the key of a provider that translates (FR-AI-006).
    pub fn start(dirs: &Dirs, secrets: Arc<dyn Secrets>) -> Result<Studio> {
        let ((wish, wishes), (tell, news), dirs) = (watch::channel(None), channel(), dirs.clone());
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let thread = std::thread::Builder::new().name("studio".into()).spawn(move || runtime.block_on(work(&dirs, secrets.as_ref(), wishes, &tell)))?;
        Ok(Studio { wish: Some(wish), news, thread: Some(thread) })
    }
}

impl Dubber for Studio {
    fn wish(&mut self, wish: Option<Wish>) {
        if let Some(w) = &self.wish {
            w.send_if_modified(|now| {
                let new = *now != wish;
                *now = wish;
                new
            });
        }
    }

    fn news(&mut self) -> Option<News> {
        self.news.try_recv().ok()
    }
}

impl Drop for Studio {
    /// Waits until every program that was started has ended.
    fn drop(&mut self) {
        self.wish = None;
        if let Some(t) = self.thread.take() {
            t.join().ok();
        }
    }
}

/// Dubs heard or worked on within this time keep their sound, whatever the limit says.
const RECENT: Duration = Duration::from_secs(3600);

/// Keeps the sound of dubs within the limit of the settings, sparing this film.
pub fn trim(dirs: &Dirs, spare: &[String]) -> Result<anuvox_core::cache::Trimmed> {
    // The sound and subtitles fetched for films from the internet go after a week unused: they
    // are fetched again in seconds when they are wanted.
    let week = Duration::from_secs(7 * 24 * 3600);
    for e in std::fs::read_dir(dirs.data.join("online")).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() > week);
        if old {
            std::fs::remove_file(e.path()).ok();
        }
    }
    let config = Config::load(dirs)?;
    let cache = Cache::open(&dirs.data.join("anuvox.db"), &dirs.data.join("clips"))?;
    cache.trim((config.dub.limit_gb.max(0.0) * 1e9) as u64, spare, RECENT)
}

async fn work(dirs: &Dirs, secrets: &dyn Secrets, mut wishes: watch::Receiver<Option<Wish>>, tell: &Sender<News>) {
    if let Err(e) = trim(dirs, &[]) {
        tracing::warn!("the sound of old dubs could not be trimmed: {e:#}");
    }
    let mut failures = 0;
    // A closed studio still holds its last wish, so this is what ends the loop.
    while wishes.has_changed().is_ok() {
        let Some(wish) = wishes.borrow_and_update().clone() else {
            wishes.changed().await.ok();
            failures = 0;
            continue;
        };
        let (place, want) = watch::channel(wish.want);
        // Dropping the work ends its programs; what is finished is stored.
        let ended = tokio::select! {
            r = make(dirs, secrets, &wish, want, tell) => Some(r),
            () = other_wish(&mut wishes, &wish, &place) => None,
            () = other_engines(dirs, &wish.target) => {
                tracing::info!("the engines were changed in the settings");
                None
            }
        };
        let Some(result) = ended else {
            failures = 0;
            // Every start runs programs, so no mistake may ever start them in a row.
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let wait = match &result {
            Ok(()) => None,
            Err(e) if e.chain().any(|c| c.is::<Hopeless>()) => None,
            Err(e) if e.chain().any(|c| c.is::<UsedUp>()) => Some(USED_UP),
            Err(_) => Some((Duration::from_secs(60) * 2u32.saturating_pow(failures)).min(LONGEST_WAIT)),
        };
        if let Err(e) = result {
            failures += 1;
            tracing::warn!("dub: {e:#}");
            tell.send(News::Failed { key: wish.key.clone(), target: wish.target.clone(), captions: wish.captions, reason: format!("{e:#}"), again_in: wait }).ok();
        }
        let pause = async {
            match wait {
                Some(w) => tokio::time::sleep(w).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = pause => {}
            () = other_wish(&mut wishes, &wish, &place) => failures = 0,
            () = other_engines(dirs, &wish.target) => failures = 0,
        }
    }
}

/// Passes on where the film is, until something else is wanted.
async fn other_wish(wishes: &mut watch::Receiver<Option<Wish>>, now: &Wish, place: &watch::Sender<Want>) {
    while wishes.changed().await.is_ok() {
        match &*wishes.borrow_and_update() {
            Some(w) if w.same(now) => drop(place.send_replace(w.want)),
            _ => return,
        }
    }
}

/// Everything in the settings that makes it another dub.
fn chosen(dirs: &Dirs, target: &str) -> Option<String> {
    let c = Config::load(dirs).ok()?; // a file with a mistake changes nothing
    let t = &c.translation;
    Some(format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        c.asr,
        t.spend_cap,
        t.price_in,
        t.price_out,
        t.provider,
        t.provider_model,
        t.model,
        t.effort,
        c.voices.get(target),
        c.omnivoice,
        c.voice_engines,
        c.local_model,
        c.privacy
    ))
}

async fn other_engines(dirs: &Dirs, target: &str) {
    let written = || std::fs::metadata(Config::path(dirs)).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    let (mut last, before) = (written(), chosen(dirs, target));
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = written();
        if now != last {
            last = now;
            let new = chosen(dirs, target);
            if new.is_some() && new != before {
                return;
            }
        }
    }
}

async fn make(dirs: &Dirs, secrets: &dyn Secrets, wish: &Wish, want: watch::Receiver<Want>, tell: &Sender<News>) -> Result<()> {
    let config = Config::load(dirs)?;
    let target = lang::target(&wish.target)?;
    let (film, track) = (wish.film.clone(), wish.track);
    let cache = Cache::open(&dirs.data.join("anuvox.db"), &dirs.data.join("clips"))?;
    let address = film.to_string_lossy().into_owned();
    // A film from the internet: its sound is fetched while the work goes on, and read from the
    // site until it is there. Ending the work ends the fetch; the next one begins it again.
    let (media, _fetching) = if online::is_link(&address) {
        from_the_internet(dirs, &config, &cache, &address, target.code).await?
    } else {
        (tokio::task::spawn_blocking(move || Media::open(&film)).await??.with_track(track), None)
    };
    // A program that is not there will not come by itself. When the settings name another one,
    // the work begins anew anyway.
    let hopeless = |e: anyhow::Error| Hopeless(format!("{e:#}"));
    let asr = engines::recognizer(dirs, &config).map_err(hopeless)?;
    // A key entered later does not change the settings file: that failure is tried again.
    let translator = Translation::new(dirs, &config, secrets, target).map_err(|e| if e.is::<engines::NoKey>() { e } else { hopeless(e).into() });
    if wish.captions {
        return make_captions(&cache, &media, &asr, translator, wish, want, tell).await;
    }
    let mut translator = translator?;
    let tts = engines::voice(dirs, &config, target).map_err(hopeless)?;
    let opts = Options {
        target,
        source: wish.source.clone(),
        max_rate: config.dub.max_rate,
        origin: wish.origin.clone(),
        subtitles: config.dub.subtitles,
        version: wish.version.clone(),
        speakers: config.dub.speakers,
        voices: wish.voices,
    };
    let speakers = engines::prints(dirs, &config);
    let parts = Engines { asr: &asr, translator: &mut translator, tts: tts.as_ref(), prints: speakers.as_ref().map(|p| p as &dyn anuvox_core::engine::Prints) };
    let (key, tell_one) = (wish.key.clone(), tell.clone());
    let seconds = media.seconds;
    let mut grown = |dub: &Dub, step| {
        let done = (dub.covered(seconds) / seconds).min(1.0);
        tell_one.send(News::Grown { key: key.clone(), dub: Arc::new(dub.clone()), step, done }).ok();
    };
    let dub = pieces::make(&media, &cache, parts, &opts, want, &mut grown).await?;
    tell.send(News::Finished { key: wish.key.clone(), dub: Arc::new(dub) }).ok();
    if let Err(e) = trim(dirs, std::slice::from_ref(&wish.key)) {
        tracing::warn!("the sound of old dubs could not be trimmed: {e:#}");
    }
    Ok(())
}

/// Writes subtitles for the film into Anuvox's own folder, and tells whenever there are more.
async fn make_captions(
    cache: &Cache,
    media: &Media,
    asr: &dyn anuvox_core::engine::Asr,
    mut translator: Result<Translation>,
    wish: &Wish,
    want: watch::Receiver<Want>,
    tell: &Sender<News>,
) -> Result<()> {
    let target = lang::target(&wish.target)?;
    let file = captions::file(cache, &wish.key, wish.track, target.code);
    let mut grown = |c: &captions::Captions| {
        captions::save(cache, &file, c)?;
        let news = News::Captions { key: wish.key.clone(), target: target.code.into(), file: file.clone(), step: c.step, done: c.done, whole: c.whole };
        tell.send(news).ok();
        Ok(())
    };
    let translator = match &mut translator {
        Ok(t) => Ok(t as &mut dyn Translator),
        Err(_) => Err(translator.err().expect("just seen")),
    };
    captions::make(media, cache, (asr, translator), target, wish.source.as_deref(), want, &mut grown).await
}

/// The sound of a film from the internet on its way. When the work ends, so does the fetch,
/// and the mark that says it is going on.
struct Fetching {
    task: tokio::task::JoinHandle<()>,
    mark: std::path::PathBuf,
}

impl Drop for Fetching {
    fn drop(&mut self) {
        // yt-dlp is ended with the task: it is started to be killed when it is let go.
        self.task.abort();
        std::fs::remove_file(&self.mark).ok();
    }
}

/// Fetches the sound of a link, trying another format where the site refuses one (see
/// `online::TRIES`).
async fn fetch_sound(y: &online::Ytdlp, url: &str, to: &std::path::Path, said: &std::path::Path) -> Result<()> {
    let mut tries = online::SoundTries::new(url, to, said);
    while let Some(c) = tries.next(y) {
        let out = tokio::process::Command::from(c).stdin(std::process::Stdio::null()).kill_on_drop(true).output().await?;
        if tries.ended(&out)? {
            return Ok(());
        }
    }
    Err(tries.gave_up())
}

/// How long what yt-dlp said about a link is believed: the address of its sound stops working
/// after some hours.
const RESOLVED_FOR: u64 = 3600;

/// A film from the internet, as yt-dlp describes it, with its subtitles fetched, and the
/// fetch of its sound if that is not there yet. The sound comes first: it takes longest.
async fn from_the_internet(dirs: &Dirs, config: &Config, cache: &Cache, address: &str, target: &str) -> Result<(Media, Option<Fetching>)> {
    let y = online::ytdlp(dirs, config);
    let note = format!("online {}", online::key(address));
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let known: Option<(u64, online::Online)> = cache.recall(&note)?;
    let folder = dirs.data.join("online");
    let stem = online::file_stem(&online::key(address));
    let o = match known.filter(|(at, _)| now.saturating_sub(*at) < RESOLVED_FOR) {
        Some((_, o)) => o,
        None => {
            let (y2, url, keep) = (y.clone(), address.to_string(), online::said_file(&folder, &online::key(address)));
            let o = tokio::task::spawn_blocking(move || y2.resolve_keeping(&url, Some(&keep))).await?.map_err(|e| {
                // A site that cannot be reached, or asks to wait, may answer later; the rest stays as it is.
                let why = format!("{e:#}");
                if why.contains("cannot be reached") || why.contains("wait a while") { e } else { Hopeless(why).into() }
            })?;
            cache.keep(&note, &(now, &o))?;
            o
        }
    };
    tracing::debug!("{address}: resolved");
    if o.live {
        return Err(Hopeless("live streams cannot be dubbed yet".into()).into());
    }
    if let Some(why) = online::unplayable(&o) {
        return Err(Hopeless(why).into());
    }
    if o.seconds <= 0.0 {
        return Err(Hopeless("the site does not say how long the film is, so it cannot be dubbed".into()).into());
    }
    let media = Media::online(&o, &folder);
    std::fs::create_dir_all(&folder)?;
    let fetching = if !media.path.is_file() && o.sound_alone {
        let mark = media.fetch_mark();
        std::fs::write(&mark, b"")?;
        let (to, url, done, said) = (media.path.clone(), address.to_string(), mark.clone(), online::said_file(&folder, &o.key));
        let task = tokio::spawn(async move {
            if let Err(e) = fetch_sound(&y, &url, &to, &said).await {
                tracing::warn!("the sound of {url} could not be fetched: {e:#}");
            }
            std::fs::remove_file(&done).ok();
        });
        Some(Fetching { task, mark })
    } else {
        None
    };
    // The subtitles that may be read: in the language of the dub, the spoken one, English.
    let wanted: Vec<&str> = [Some(target), o.language.as_deref(), Some("en")].into_iter().flatten().collect();
    let (o2, folder2, stem2) = (o.clone(), folder.clone(), stem.clone());
    let wanted: Vec<String> = wanted.into_iter().map(String::from).collect();
    let failed = tokio::task::spawn_blocking(move || online::Ytdlp::fetch_subtitles(&o2, &wanted.iter().map(String::as_str).collect::<Vec<_>>(), &folder2, &stem2)).await?;
    if !failed.is_empty() {
        tracing::warn!("some subtitles of {address} could not be fetched: {}", failed.join("; "));
    }
    tracing::debug!("{address}: subtitles fetched");
    Ok((media, fetching))
}

/// Translates as the settings say: through Claude Code, or through a provider reached with a key
/// (FR-AI-006). Another provider or model makes another dub (`chosen`); one never stands in for
/// the other.
enum Translation {
    Claude(Box<Claude>),
    Api(Box<ApiTranslator>, Dirs),
}

impl Translation {
    fn new(dirs: &Dirs, config: &Config, secrets: &dyn Secrets, target: Lang) -> Result<Translation> {
        Ok(if config.translation.provider.is_empty() {
            Translation::Claude(Box::new(Claude::new(dirs, config, target)?))
        } else {
            Translation::Api(Box::new(engines::api_translator(dirs, config, secrets, target)?), dirs.clone())
        })
    }

    fn on_this_computer(&self) -> bool {
        match self {
            Translation::Claude(_) => false,
            Translation::Api(a, _) => a.on_this_computer(),
        }
    }

    fn dirs(&self) -> &Dirs {
        match self {
            Translation::Claude(c) => &c.dirs,
            Translation::Api(_, dirs) => dirs,
        }
    }

    fn inner(&mut self) -> &mut dyn Translator {
        match self {
            Translation::Claude(c) => c.as_mut(),
            Translation::Api(a, _) => a.as_mut(),
        }
    }
}

#[async_trait]
impl Translator for Translation {
    fn id(&self) -> String {
        match self {
            Translation::Claude(c) => c.id(),
            Translation::Api(a, _) => a.id(),
        }
    }
    async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
        // "Local only" switched on counts from this batch, not from when the dub begins anew.
        if let Ok(config) = Config::load(self.dirs())
            && config.privacy.local_only
            && !self.on_this_computer()
        {
            config.may_use(None).map_err(|e| Hopeless(format!("{e:#}")))?;
        }
        self.inner().translate(items).await
    }
    fn terms(&self) -> BTreeMap<String, String> {
        match self {
            Translation::Claude(c) => c.terms(),
            Translation::Api(a, _) => a.terms(),
        }
    }
    fn learn(&mut self, terms: BTreeMap<String, String>) {
        self.inner().learn(terms);
    }
    fn warm_up(&mut self) {
        self.inner().warm_up();
    }
}

/// Translates through the Claude profile that is chosen at that moment (FR-CC-009).
struct Claude {
    dirs: Dirs,
    target: Lang,
    profile: Option<ClaudeProfile>,
    inner: ClaudeTranslator,
}

impl Claude {
    fn new(dirs: &Dirs, config: &Config, target: Lang) -> Result<Claude> {
        let profile = config.translation_profile()?.cloned();
        let inner = ClaudeTranslator::new(engines::claude(config, profile.as_ref())?, target);
        Ok(Claude { dirs: dirs.clone(), target, profile, inner })
    }

    fn follow_settings(&mut self) -> Result<()> {
        let Ok(config) = Config::load(&self.dirs) else { return Ok(()) };
        let same = |a: &ClaudeProfile, b: &ClaudeProfile| (&a.config_dir, &a.binary) == (&b.config_dir, &b.binary);
        let unchanged = match (config.translation_profile()?, &self.profile) {
            (None, None) => true,
            (Some(a), Some(b)) => same(a, b),
            _ => false,
        };
        if !unchanged {
            let terms = self.inner.terms();
            *self = Claude::new(&self.dirs, &config, self.target)?;
            self.inner.learn(terms);
        }
        Ok(())
    }
}

#[async_trait]
impl Translator for Claude {
    fn id(&self) -> String {
        self.inner.id()
    }
    async fn translate(&mut self, items: &[TranslateItem]) -> Result<Vec<(u32, String)>> {
        self.follow_settings()?;
        let answer = self.inner.translate(items).await;
        if answer.as_ref().is_err_and(|e| !e.is::<UsedUp>())
            && let Ok(account) = engines::claude(&Config::load(&self.dirs)?, self.profile.as_ref())?.account().await
            && !account.logged_in
        {
            let name = self.profile.as_ref().map_or("default", |p| &p.name);
            bail!("the Claude profile '{name}' is not logged in");
        }
        answer
    }
    fn terms(&self) -> BTreeMap<String, String> {
        self.inner.terms()
    }
    fn learn(&mut self, terms: BTreeMap<String, String>) {
        self.inner.learn(terms);
    }
    fn warm_up(&mut self) {
        self.inner.warm_up();
    }
}

fn now<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(work)
}

/// Lets the chosen voice of a language speak a sentence. Waits for it.
pub fn sample(dirs: &Dirs, config: &Config, target: &str) -> Result<Audio> {
    let target = lang::target(target)?;
    let tts = engines::voice(dirs, config, target)?;
    let mut spoken = None;
    now(tts.speak(&[(1, lang::sample(target.code).into())], target, &mut |_, audio| {
        spoken = Some(audio);
        Ok(())
    }))?;
    spoken.filter(|a| !a.samples.is_empty()).ok_or_else(|| anyhow!("the voice engine said nothing"))
}

/// What dubbing into this language needs and does not find, each as a sentence.
pub fn missing(dirs: &Dirs, config: &Config, target: &str) -> Vec<String> {
    let parts = [
        engines::recognizer(dirs, config).map(drop),
        if config.translation.provider.is_empty() {
            config.translation_profile().and_then(|p| engines::claude(config, p)).map(drop)
        } else {
            engines::translating_provider(config)
                .and_then(|p| if p.kind == config::ProviderKind::Local { engines::local_spec(dirs, config, &config.translation.provider_model).map(drop) } else { Ok(()) })
        },
        lang::target(target).and_then(|t| engines::voice(dirs, config, t)).map(drop),
        config::program("ffmpeg".as_ref()).map(drop),
    ];
    parts.into_iter().filter_map(Result::err).map(|e| format!("{e:#}")).collect()
}

/// Whether speakers can be told apart with what is installed and set.
pub fn tells_speakers(dirs: &Dirs, config: &Config) -> bool {
    engines::prints(dirs, config).is_some()
}

/// The login of a profile, for showing it in the settings. Waits, so not for the window's thread.
pub fn account(config: &Config, profile: Option<&ClaudeProfile>) -> Result<Account> {
    let claude = engines::claude_code(config, profile)?;
    now(claude.account())
}
