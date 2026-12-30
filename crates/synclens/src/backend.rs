//! `Backend`, the QML singleton through which the windows reach the core. It
//! holds the app's state; QML only shows it. Lists cross over as JSON.

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use ksni::blocking::{Handle, TrayMethods};
use serde::{Deserialize, Serialize};
use serde_json::json;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use synclens_core::crash::CrashLimiter;
use synclens_core::health::{Health, Monitor};
use synclens_core::links::{self, LinkAction};
use synclens_core::request::FileRequest;
use synclens_core::settings::{self, Instance, Settings};
use synclens_core::single::Message;
use synclens_core::update::{self, Installer, Kind, Release};
use synclens_core::{autostart, desktop, local, login, theme};

use crate::tray::{self, Entry, Event, SyncTray};
use crate::{ID, LAUNCH, VERSION};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// `[{instanceId, name, url}]`
        #[qproperty(QString, instances, READ, NOTIFY)]
        #[qproperty(QString, theme_script, READ, NOTIFY)]
        /// The page's half of the file manager integration.
        #[qproperty(QString, file_script, READ, CONSTANT)]
        /// `{version, url, canInstall, note}`: a newer release, or "". `note`
        /// says what installing involves, or why it is not possible here.
        #[qproperty(QString, update, READ, NOTIFY)]
        /// What the update is doing, or how it ended.
        #[qproperty(QString, update_status, READ, NOTIFY)]
        /// The installer's output, after it failed.
        #[qproperty(QString, update_log, READ, NOTIFY)]
        #[qproperty(bool, installing, READ, NOTIFY)]
        type Backend = super::BackendRust;

        /// Starts everything once the windows exist.
        #[qinvokable]
        fn start(self: Pin<&mut Backend>);

        #[qsignal]
        fn quit_requested(self: Pin<&mut Backend>);

        #[qsignal]
        fn show_requested(self: Pin<&mut Backend>, id: &QString);

        #[qsignal]
        fn message(self: Pin<&mut Backend>, title: &QString, text: &QString);

        #[qsignal]
        fn open_url_requested(self: Pin<&mut Backend>, url: &QString);

        // ---- one instance's page ----

        /// `health` is "unknown", "running", "stopped" or "unreachable".
        #[qsignal]
        fn health_changed(self: Pin<&mut Backend>, id: &QString, health: &QString);

        #[qsignal]
        fn reconnect_requested(self: Pin<&mut Backend>, id: &QString);

        #[qinvokable]
        fn probe_now(self: &Backend, id: &QString);

        /// Whether to reload after the page's process died.
        #[qinvokable]
        fn page_crashed(self: Pin<&mut Backend>, id: &QString) -> bool;

        /// Forgets earlier crashes, once the user asks for a new page.
        #[qinvokable]
        fn reset_crashes(self: Pin<&mut Backend>, id: &QString);

        /// "load", "open" (on the desktop) or "drop".
        #[qinvokable]
        fn link_action(
            self: &Backend,
            id: &QString,
            url: &QString,
            main_frame: bool,
            clicked: bool,
        ) -> QString;

        /// The same for a link that asked for a new window.
        #[qinvokable]
        fn new_window_action(self: &Backend, url: &QString) -> QString;

        /// `[x, y, width, height]`
        #[qinvokable]
        fn window_geometry(self: &Backend, id: &QString) -> QString;

        #[qinvokable]
        fn save_window(
            self: Pin<&mut Backend>,
            id: &QString,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
        );

        // ---- logins ----

        #[qinvokable]
        fn login_key(self: &Backend, id: &QString, request_url: &QString) -> QString;

        #[qinvokable]
        fn saved_username(self: &Backend, key: &QString) -> QString;

        /// Looks up a saved login; `login_loaded` brings the answer.
        #[qinvokable]
        fn load_login(self: Pin<&mut Backend>, key: &QString);

        #[qsignal]
        fn login_loaded(
            self: Pin<&mut Backend>,
            key: &QString,
            found: bool,
            username: &QString,
            password: &QString,
        );

        /// Saves a login, or forgets it.
        #[qinvokable]
        fn remember_login(
            self: Pin<&mut Backend>,
            key: &QString,
            username: &QString,
            password: &QString,
            remember: bool,
        );

        // ---- the file manager ----

        /// Whether Resilio Sync on this machine serves the instance.
        #[qinvokable]
        fn is_local(self: Pin<&mut Backend>, id: &QString) -> bool;

        /// The same for a call from a page, which must be the instance's own.
        #[qinvokable]
        fn may_use_files(self: Pin<&mut Backend>, id: &QString, page_url: &QString) -> bool;

        /// Opens a folder, or shows a file in its folder. False when the path
        /// does not exist here.
        #[qinvokable]
        fn open_path(self: Pin<&mut Backend>, path: &QString) -> bool;

        /// Shows the desktop's file dialog; `paths_chosen` brings the answer.
        #[qinvokable]
        fn choose_paths(
            self: Pin<&mut Backend>,
            id: &QString,
            request: i32,
            folders: bool,
            multiple: bool,
            start: &QString,
        );

        /// `paths` is a JSON list, or "" when the desktop has no such dialog.
        #[qsignal]
        fn paths_chosen(self: Pin<&mut Backend>, id: &QString, request: i32, paths: &QString);

        /// The JSON list of paths for `file:` URLs, one per line.
        #[qinvokable]
        fn local_paths(self: &Backend, urls: &QString) -> QString;

        #[qinvokable]
        fn file_url(self: &Backend, path: &QString) -> QString;

        /// Shows a notification that opens the instance when clicked.
        #[qinvokable]
        fn notify(self: Pin<&mut Backend>, id: &QString, title: &QString, text: &QString);

        /// Script to run in the instance's page until it returns true.
        #[qsignal]
        fn page_request(self: Pin<&mut Backend>, id: &QString, script: &QString);

        #[qsignal]
        fn remove_everywhere_requested(self: Pin<&mut Backend>, path: &QString);

        /// The user confirmed the above.
        #[qinvokable]
        fn remove_everywhere(self: Pin<&mut Backend>, path: &QString);

        // ---- settings ----

        #[qinvokable]
        fn is_valid_url(self: &Backend, url: &QString) -> bool;

        /// The settings dialog's contents.
        #[qinvokable]
        fn settings(self: &Backend, id: &QString) -> QString;

        #[qinvokable]
        fn save_settings(self: Pin<&mut Backend>, id: &QString, values: &QString);

        /// Creates the folder for the user's themes if need be.
        #[qinvokable]
        fn open_themes_folder(self: Pin<&mut Backend>);

        #[qinvokable]
        fn default_instance(self: &Backend) -> QString;

        /// `list` as in `instances`; an entry without an id is new.
        #[qinvokable]
        fn save_instances(self: Pin<&mut Backend>, list: &QString, default_id: &QString);

        #[qinvokable]
        fn new_id(self: &Backend) -> QString;

        // ---- updates ----

        /// Looks for a newer release. `tell` also reports that there is none.
        #[qinvokable]
        fn check_for_updates(self: Pin<&mut Backend>, tell: bool);

        /// Installs the release that was found, then restarts the app.
        #[qinvokable]
        fn install_update(self: Pin<&mut Backend>);
    }

    impl cxx_qt::Threading for Backend {}
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Keeps the check at each start from competing with it.
const FIRST_CHECK: Duration = Duration::from_secs(60);

/// An instance and its health checks.
struct Live {
    instance: Instance,
    health: Health,
    monitor: Option<Monitor>,
    crashes: CrashLimiter,
    /// As last logged.
    local: Option<bool>,
}

impl Live {
    fn new(instance: Instance) -> Self {
        Self {
            instance,
            health: Health::Unknown,
            monitor: None,
            crashes: CrashLimiter::default(),
            local: None,
        }
    }
}

pub struct BackendRust {
    instances: QString,
    theme_script: QString,
    file_script: QString,
    update: QString,
    update_status: QString,
    update_log: QString,
    config_dir: PathBuf,
    settings: Settings,
    live: Vec<Live>,
    tray: Option<Handle<SyncTray>>,
    requests: u32,
    installer: Installer,
    release: Option<Release>,
    installing: bool,
}

impl Default for BackendRust {
    fn default() -> Self {
        let config_dir = settings::config_dir();
        let settings = Settings::load(&config_dir);
        let live: Vec<_> = settings.instances().into_iter().map(Live::new).collect();
        Self {
            instances: instances_json(&live),
            theme_script: q(&theme::script(&settings.theme(), &config_dir)),
            file_script: q(include_str!("../../../resources/fs/fs-bridge.js")),
            update: QString::default(),
            update_status: QString::default(),
            update_log: QString::default(),
            config_dir,
            settings,
            live,
            tray: None,
            requests: 0,
            installer: Installer::detect(ID, &data_home()),
            release: None,
            installing: false,
        }
    }
}

fn q(text: &str) -> QString {
    QString::from(text)
}

fn data_home() -> PathBuf {
    let absolute = |dir: &PathBuf| dir.is_absolute();
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(absolute)
        .or_else(|| Some(std::env::home_dir()?.join(".local/share")))
        .unwrap_or_default()
}

fn instances_json(live: &[Live]) -> QString {
    let list: Vec<_> = live
        .iter()
        .map(|l| json!({"instanceId": l.instance.id, "name": l.instance.name, "url": l.instance.url}))
        .collect();
    q(&json!(list).to_string())
}

fn health_name(health: Health) -> QString {
    q(&health.label().to_lowercase())
}

fn action_name(action: LinkAction) -> QString {
    q(match action {
        LinkAction::Load => "load",
        LinkAction::OpenExternally => "open",
        LinkAction::Drop => "drop",
    })
}

fn file_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The settings dialog's fields.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Form {
    name: String,
    url: String,
    start_minimized: bool,
    launch_on_login: bool,
    notifications: bool,
    check_for_updates: bool,
    theme: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedInstance {
    instance_id: String,
    name: String,
    url: String,
}

impl qobject::Backend {
    fn start(mut self: Pin<&mut Self>) {
        self.as_mut().show_tray();
        for id in self.ids() {
            self.as_mut().start_monitor(&id);
        }
        self.as_mut().watch_themes();
        self.as_mut().listen();
        if let Err(e) = autostart::refresh(self.config_home(), ID) {
            eprintln!("SyncLens: cannot update the autostart entry: {e}");
        }
        if !self.settings.start_minimized() {
            self.as_mut().show_default(None);
        }
        if let Some(request) = LAUNCH.get().and_then(|launch| launch.request.clone()) {
            self.as_mut().handle_request(request);
        }
        self.schedule_update_checks();
    }

    /// Later launches, and signals to quit.
    fn listen(self: Pin<&mut Self>) {
        if let Some(claim) = LAUNCH.get().and_then(|launch| launch.claim.as_ref()) {
            let qt = self.qt_thread();
            let listening = claim.listen(move |message| {
                // Fails only while the app is quitting.
                let _ = qt.queue(move |backend| match message {
                    Message::Activate(token) => backend.show_default(token),
                    Message::File(request) => backend.handle_request(request),
                });
            });
            if let Err(e) = listening {
                eprintln!("SyncLens: cannot listen for later launches: {e}");
            }
        }
        let qt = self.qt_thread();
        match Signals::new([SIGTERM, SIGINT]) {
            Ok(mut signals) => {
                thread::spawn(move || {
                    for _ in signals.forever() {
                        let _ = qt.queue(|backend| backend.quit_requested());
                    }
                });
            }
            Err(e) => eprintln!("SyncLens: cannot catch signals: {e}"),
        }
    }

    fn config_home(&self) -> &Path {
        self.config_dir.parent().unwrap_or(&self.config_dir)
    }

    fn ids(&self) -> Vec<String> {
        self.live.iter().map(|l| l.instance.id.clone()).collect()
    }

    fn find(&self, id: &str) -> Option<&Live> {
        self.live.iter().find(|l| l.instance.id == id)
    }

    /// Changes one instance's state.
    fn with<T>(self: Pin<&mut Self>, id: &str, change: impl FnOnce(&mut Live) -> T) -> Option<T> {
        let rust = self.rust_mut().get_mut();
        let live = rust.live.iter_mut().find(|l| l.instance.id == id)?;
        Some(change(live))
    }

    fn url_of(&self, id: &QString) -> String {
        let live = self.find(&id.to_string());
        live.map(|l| l.instance.url.clone()).unwrap_or_default()
    }

    // ---- windows -----------------------------------------------------------

    fn show(self: Pin<&mut Self>, id: &str, token: Option<String>) {
        if let Some(token) = token {
            // On Wayland a window may take focus only with this.
            // SAFETY: on the GUI thread, which is where Qt's Wayland plugin
            // reads this. Qt's own tray icon sets it this way.
            unsafe { std::env::set_var("XDG_ACTIVATION_TOKEN", token) };
        }
        self.show_requested(&q(id));
    }

    fn show_default(self: Pin<&mut Self>, token: Option<String>) {
        let id = self.settings.default_instance().id;
        self.show(&id, token);
    }

    fn window_geometry(&self, id: &QString) -> QString {
        let id = id.to_string();
        let (x, y) = self.settings.window_position(&id);
        let (width, height) = self.settings.window_size(&id);
        q(&json!([x, y, width, height]).to_string())
    }

    fn save_window(self: Pin<&mut Self>, id: &QString, x: i32, y: i32, width: i32, height: i32) {
        let mut rust = self.rust_mut();
        rust.settings
            .set_window(&id.to_string(), (x, y), (width, height));
    }

    fn page_crashed(self: Pin<&mut Self>, id: &QString) -> bool {
        let reload = |live: &mut Live| live.crashes.should_reload(Instant::now());
        self.with(&id.to_string(), reload).unwrap_or(false)
    }

    fn reset_crashes(self: Pin<&mut Self>, id: &QString) {
        self.with(&id.to_string(), |live| live.crashes.reset());
    }

    fn link_action(&self, id: &QString, url: &QString, main: bool, clicked: bool) -> QString {
        let url = url.to_string();
        action_name(links::navigation(&self.url_of(id), &url, main, clicked))
    }

    fn new_window_action(&self, url: &QString) -> QString {
        action_name(links::external(&url.to_string()))
    }

    // ---- health and tray ---------------------------------------------------

    fn start_monitor(mut self: Pin<&mut Self>, id: &str) {
        let Some(url) = self.find(id).map(|l| l.instance.url.clone()) else {
            return;
        };
        let qt = self.qt_thread();
        let (its_id, its_url) = (id.to_owned(), url.clone());
        let changed = move |health| {
            let (id, url) = (its_id.clone(), its_url.clone());
            let _ = qt.queue(move |backend| {
                // Not from checks of an address it had before.
                if backend.find(&id).is_some_and(|l| l.instance.url == url) {
                    backend.set_health(&id, health);
                }
            });
        };
        let monitor = Monitor::start(url, self.settings.health_interval(), changed);
        self.as_mut().with(id, |live| live.monitor = Some(monitor));
    }

    fn set_health(mut self: Pin<&mut Self>, id: &str, health: Health) {
        self.as_mut().with(id, |live| live.health = health);
        self.update_tray();
        self.health_changed(&q(id), &health_name(health));
    }

    fn probe_now(&self, id: &QString) {
        let live = self.find(&id.to_string());
        if let Some(monitor) = live.and_then(|l| l.monitor.as_ref()) {
            monitor.probe_now();
        }
    }

    fn tray_entries(&self) -> Vec<Entry> {
        let entry = |l: &Live| Entry {
            id: l.instance.id.clone(),
            name: l.instance.name.clone(),
            health: l.health,
        };
        self.live.iter().map(entry).collect()
    }

    fn show_tray(mut self: Pin<&mut Self>) {
        let qt = self.qt_thread();
        let tray = SyncTray {
            entries: self.tray_entries(),
            default: self.settings.default_instance().id,
            icons: tray::icon_dir()
                .inspect_err(|e| eprintln!("SyncLens: cannot save the tray icons: {e}"))
                .ok(),
            send: Box::new(move |event| {
                let _ = qt.queue(move |backend| backend.tray_event(event));
            }),
        };
        // At login the desktop's tray may start after us, so wait for it.
        let tray = tray
            .assume_sni_available(true)
            .spawn()
            .inspect_err(|e| eprintln!("SyncLens: no tray icon: {e}"))
            .ok();
        self.as_mut().rust_mut().tray = tray;
    }

    fn update_tray(&self) {
        if let Some(tray) = &self.tray {
            let (entries, default) = (self.tray_entries(), self.settings.default_instance().id);
            tray.update(|tray| {
                tray.entries = entries;
                tray.default = default;
            });
        }
    }

    fn tray_event(self: Pin<&mut Self>, event: Event) {
        match event {
            Event::Open(id, token) => self.show(&id, token),
            Event::Refresh(id) => self.probe_now(&q(&id)),
            Event::Reconnect(id) => self.reconnect_requested(&q(&id)),
            Event::Quit => self.quit_requested(),
        }
    }

    // ---- logins ------------------------------------------------------------

    fn login_key(&self, id: &QString, request_url: &QString) -> QString {
        q(&login::key(&self.url_of(id), &request_url.to_string()))
    }

    fn saved_username(&self, key: &QString) -> QString {
        let username = self.settings.username(&key.to_string());
        q(&username.unwrap_or_default())
    }

    fn load_login(self: Pin<&mut Self>, key: &QString) {
        let key = key.to_string();
        let settings = self.settings.clone();
        let qt = self.qt_thread();
        thread::spawn(move || {
            let login = login::load(&settings, &key).unwrap_or_else(|e| {
                eprintln!("SyncLens: {e}");
                None
            });
            let _ = qt.queue(move |backend| {
                let (username, password) = login
                    .as_ref()
                    .map_or(("", ""), |l| (l.username.as_str(), l.password.as_str()));
                backend.login_loaded(&q(&key), login.is_some(), &q(username), &q(password));
            });
        });
    }

    fn remember_login(
        self: Pin<&mut Self>,
        key: &QString,
        username: &QString,
        password: &QString,
        remember: bool,
    ) {
        let (key, password) = (key.to_string(), password.to_string());
        if remember {
            let mut rust = self.rust_mut();
            rust.settings.set_username(&key, &username.to_string());
            thread::spawn(move || {
                if let Err(e) = login::save(&key, &password) {
                    eprintln!("SyncLens: cannot save the login: {e}");
                }
            });
        } else {
            self.forget_login(key);
        }
    }

    fn forget_login(self: Pin<&mut Self>, key: String) {
        self.rust_mut().settings.clear_username(&key);
        thread::spawn(move || {
            if let Err(e) = login::clear(&key) {
                eprintln!("SyncLens: cannot forget the login: {e}");
            }
        });
    }

    // ---- file manager ------------------------------------------------------

    fn is_local(self: Pin<&mut Self>, id: &QString) -> bool {
        let url = self.url_of(id);
        let found = local::served_locally(&url);
        let local = found.is_ok();
        let changed = self.with(&id.to_string(), |live| {
            live.local.replace(local) != Some(local)
        });
        if changed == Some(true) {
            match found {
                Ok(()) => eprintln!("SyncLens: file manager integration on for {url}"),
                Err(why) => eprintln!("SyncLens: file manager integration off for {url}: {why}"),
            }
        }
        local
    }

    fn may_use_files(self: Pin<&mut Self>, id: &QString, page_url: &QString) -> bool {
        links::same_origin(&self.url_of(id), &page_url.to_string()) && self.is_local(id)
    }

    fn open_path(self: Pin<&mut Self>, path: &QString) -> bool {
        match desktop::target(&path.to_string()) {
            Ok(desktop::Target::Folder(url)) => self.open_url_requested(&q(&url)),
            Ok(desktop::Target::File { file, folder }) => {
                let qt = self.qt_thread();
                thread::spawn(move || {
                    if desktop::show_in_folder(&file).is_err() {
                        let _ = qt.queue(move |backend| backend.open_url_requested(&q(&folder)));
                    }
                });
            }
            Err(_) => return false,
        }
        true
    }

    fn choose_paths(
        self: Pin<&mut Self>,
        id: &QString,
        request: i32,
        folders: bool,
        multiple: bool,
        start: &QString,
    ) {
        let (id, start) = (id.to_string(), start.to_string());
        let qt = self.qt_thread();
        thread::spawn(move || {
            let paths = match desktop::choose_paths(folders, multiple, &start) {
                Ok(paths) => json!(paths).to_string(),
                Err(e) => {
                    eprintln!("SyncLens: no desktop file dialog, using Qt's: {e}");
                    String::new()
                }
            };
            let _ = qt.queue(move |backend| backend.paths_chosen(&q(&id), request, &q(&paths)));
        });
    }

    fn local_paths(&self, urls: &QString) -> QString {
        let urls = urls.to_string();
        let paths: Vec<_> = urls.lines().filter_map(desktop::local_path).collect();
        q(&json!(paths).to_string())
    }

    fn file_url(&self, path: &QString) -> QString {
        let path = path.to_string();
        let url = Path::new(&path)
            .is_dir()
            .then(|| desktop::file_url(Path::new(&path)));
        q(&url.and_then(Result::ok).unwrap_or_default())
    }

    fn notify(self: Pin<&mut Self>, id: &QString, title: &QString, text: &QString) {
        let id = id.to_string();
        let qt = self.qt_thread();
        desktop::notify(&title.to_string(), &text.to_string(), ID, move |token| {
            let _ = qt.queue(move |backend| backend.show(&id, token));
        });
    }

    fn handle_request(self: Pin<&mut Self>, request: FileRequest) {
        // Resilio adds folders; the file manager menu also offers this on
        // files.
        if request.action == "add" && !Path::new(&request.path).is_dir() {
            let name = file_name(&request.path);
            self.message(
                &q("Add to Resilio Sync"),
                &q(&format!(
                    "Resilio Sync adds folders. Choose the folder that holds {name} instead."
                )),
            );
        } else if request.action == "remove-all" {
            // Resilio's own file browser does this without asking; from a file
            // manager menu it is too easy to pick by mistake.
            self.remove_everywhere_requested(&q(&request.path));
        } else {
            self.run_request(&request);
        }
    }

    fn remove_everywhere(self: Pin<&mut Self>, path: &QString) {
        self.run_request(&FileRequest {
            action: "remove-all".to_owned(),
            path: path.to_string(),
        });
    }

    /// A path from the file manager means something only to a Resilio Sync on
    /// this machine: the default instance if it is one, else the first.
    fn run_request(mut self: Pin<&mut Self>, request: &FileRequest) {
        let default = self.settings.default_instance().id;
        let mut order: Vec<_> = self.live.iter().map(|l| l.instance.clone()).collect();
        order.sort_by_key(|instance| instance.id != default);
        let local = order
            .into_iter()
            .find(|instance| local::served_locally(&instance.url).is_ok());
        let Some(instance) = local else {
            self.as_mut().show_default(None);
            self.message(
                &q("SyncLens"),
                &q(&format!(
                    "No Resilio Sync running on this computer is set up in SyncLens, so SyncLens \
                     cannot open {}.\n\nStart Resilio Sync, or add it under Menu > Manage \
                     Instances.",
                    request.path
                )),
            );
            return;
        };
        // Selective sync actions answer with a notification; the others show
        // something in the window.
        if !matches!(
            request.action.as_str(),
            "sync" | "remove-local" | "remove-all"
        ) {
            self.as_mut().show(&instance.id, None);
        }
        // The number lets the page ignore a repeat of a request it ran.
        self.as_mut().rust_mut().requests += 1;
        let args = json!([request.action, request.path, self.requests]);
        let script = format!(
            "window.__synclensRequest ? window.__synclensRequest.apply(null, {args}) : false"
        );
        self.page_request(&q(&instance.id), &q(&script));
    }

    // ---- settings ----------------------------------------------------------

    fn is_valid_url(&self, url: &QString) -> bool {
        links::is_web(&url.to_string())
    }

    fn settings(&self, id: &QString) -> QString {
        let instance = self.find(&id.to_string()).map(|l| l.instance.clone());
        let instance = instance.unwrap_or_else(|| self.settings.default_instance());
        let form = Form {
            name: instance.name,
            url: instance.url,
            start_minimized: self.settings.start_minimized(),
            launch_on_login: autostart::enabled(self.config_home(), ID),
            notifications: self.settings.notifications(),
            check_for_updates: self.settings.check_for_updates(),
            theme: self.settings.theme(),
        };
        let mut themes = vec![json!({"id": "", "label": "Resilio default"})];
        themes.extend(theme::available(&self.config_dir).into_iter().map(|t| {
            let label = if t.user {
                format!("{} (custom)", t.name)
            } else {
                t.name
            };
            json!({"id": t.id, "label": label})
        }));
        q(&json!({"values": form, "themes": themes}).to_string())
    }

    fn save_settings(mut self: Pin<&mut Self>, id: &QString, values: &QString) {
        let form: Form = match serde_json::from_str(&values.to_string()) {
            Ok(form) => form,
            Err(e) => {
                eprintln!("SyncLens: cannot save the settings: {e}");
                return;
            }
        };
        if let Err(e) = autostart::set(self.config_home(), ID, form.launch_on_login) {
            eprintln!("SyncLens: cannot change the autostart entry: {e}");
        }
        let mut rust = self.as_mut().rust_mut();
        rust.settings.set_start_minimized(form.start_minimized);
        rust.settings.set_launch_on_login(form.launch_on_login);
        rust.settings.set_notifications(form.notifications);
        rust.settings.set_check_for_updates(form.check_for_updates);
        rust.settings.set_theme(&form.theme);
        self.as_mut().refresh_theme();
        let id = id.to_string();
        let mut list: Vec<_> = self.live.iter().map(|l| l.instance.clone()).collect();
        if let Some(instance) = list.iter_mut().find(|i| i.id == id) {
            instance.name = form.name;
            instance.url = form.url;
        }
        self.set_instances(list);
    }

    fn default_instance(&self) -> QString {
        q(&self.settings.default_instance().id)
    }

    fn new_id(&self) -> QString {
        q(&uuid::Uuid::new_v4().to_string())
    }

    fn save_instances(mut self: Pin<&mut Self>, list: &QString, default_id: &QString) {
        let list: Vec<ListedInstance> = match serde_json::from_str(&list.to_string()) {
            Ok(list) => list,
            Err(e) => {
                eprintln!("SyncLens: cannot save the instances: {e}");
                return;
            }
        };
        let list: Vec<_> = list
            .into_iter()
            .map(|i| Instance {
                id: i.instance_id,
                name: i.name,
                url: i.url,
            })
            .collect();
        let removed: Vec<_> = self
            .live
            .iter()
            .map(|l| &l.instance)
            .filter(|old| !list.iter().any(|new| new.id == old.id))
            .map(|old| old.url.clone())
            .collect();
        let mut rust = self.as_mut().rust_mut();
        rust.settings.set_default_instance(&default_id.to_string());
        self.as_mut().set_instances(list);
        // Forget a removed instance's login, unless another uses its URL.
        for url in removed {
            if !self.live.iter().any(|l| l.instance.url == url) {
                self.as_mut().forget_login(url);
            }
        }
    }

    fn set_instances(mut self: Pin<&mut Self>, list: Vec<Instance>) {
        let mut restart = Vec::new();
        let mut rust = self.as_mut().rust_mut();
        rust.settings.set_instances(&list);
        let mut old = std::mem::take(&mut rust.live);
        for instance in list {
            let known = old.iter().position(|l| l.instance.id == instance.id);
            let same = known
                .map(|at| old.swap_remove(at))
                .filter(|l| l.instance.url == instance.url);
            if let Some(live) = same {
                rust.live.push(Live { instance, ..live });
            } else {
                restart.push(instance.id.clone());
                rust.live.push(Live::new(instance));
            }
        }
        // Stops the checks of removed ones.
        drop(old);
        rust.instances = instances_json(&rust.live);
        self.as_mut().instances_changed();
        self.update_tray();
        for id in restart {
            self.as_mut().set_health(&id, Health::Unknown);
            self.as_mut().start_monitor(&id);
        }
    }

    fn watch_themes(self: Pin<&mut Self>) {
        let qt = self.qt_thread();
        let changed = move || {
            let _ = qt.queue(|backend| backend.refresh_theme());
        };
        let watching = std::fs::create_dir_all(&self.config_dir)
            .and_then(|()| theme::watch(&self.config_dir, changed));
        if let Err(e) = watching {
            eprintln!("SyncLens: theme changes need a restart: {e}");
        }
    }

    fn refresh_theme(mut self: Pin<&mut Self>) {
        // The folder also changes for other reasons, such as saved settings.
        let script = q(&theme::script(&self.settings.theme(), &self.config_dir));
        if script != self.theme_script {
            self.as_mut().rust_mut().theme_script = script;
            self.theme_script_changed();
        }
    }

    fn open_themes_folder(self: Pin<&mut Self>) {
        let dir = theme::themes_dir(&self.config_dir);
        match std::fs::create_dir_all(&dir).and_then(|()| desktop::file_url(&dir)) {
            Ok(url) => self.open_url_requested(&q(&url)),
            Err(e) => eprintln!("SyncLens: cannot open {}: {e}", dir.display()),
        }
    }

    // ---- updates -----------------------------------------------------------

    /// At each start, so that the banner is back, and then once a day.
    fn schedule_update_checks(&self) {
        let qt = self.qt_thread();
        thread::spawn(move || {
            thread::sleep(FIRST_CHECK);
            let check = |backend: Pin<&mut Self>| {
                if backend.settings.check_for_updates() && !backend.installing {
                    backend.start_update_check(false, false);
                }
            };
            while qt.queue(check).is_ok() {
                thread::sleep(DAY);
            }
        });
    }

    fn check_for_updates(self: Pin<&mut Self>, tell: bool) {
        if !self.installing {
            self.start_update_check(true, tell);
        }
    }

    fn set_update_status(mut self: Pin<&mut Self>, status: &str) {
        self.as_mut().rust_mut().update_status = q(status);
        self.update_status_changed();
    }

    fn start_update_check(mut self: Pin<&mut Self>, asked: bool, tell: bool) {
        let mut rust = self.as_mut().rust_mut();
        rust.settings.set_last_update_check(SystemTime::now());
        if asked {
            self.as_mut().set_update_status("Checking...");
        }
        let qt = self.qt_thread();
        thread::spawn(move || {
            let found = update::check(VERSION);
            let _ = qt.queue(move |backend| backend.update_checked(found, asked, tell));
        });
    }

    fn update_checked(
        mut self: Pin<&mut Self>,
        found: Result<Option<Release>, String>,
        asked: bool,
        tell: bool,
    ) {
        let (title, text) = match found {
            Ok(Some(release)) => {
                let version = release.version.clone();
                self.as_mut().offer(release);
                if !asked {
                    self.announce_update(&version);
                }
                return;
            }
            // Nobody asked, so this is not news.
            _ if !asked => return,
            Ok(None) => (
                "No updates",
                format!("SyncLens {VERSION} is the latest version."),
            ),
            Err(e) => (
                "Update check failed",
                format!("Could not check for updates: {e}"),
            ),
        };
        self.as_mut().set_update_status(&text);
        if tell {
            self.message(&q(title), &q(&text));
        }
    }

    /// Shows the banner.
    fn offer(mut self: Pin<&mut Self>, release: Release) {
        let (can_install, note) = match &self.installer.kind {
            Ok(Kind::Arch) => (
                true,
                "Installing the Arch package asks for your password.".to_owned(),
            ),
            Ok(Kind::User) => (true, String::new()),
            Err(reason) => (false, reason.clone()),
        };
        let update = json!({
            "version": release.version, "url": release.url, "canInstall": can_install, "note": note,
        });
        let status = format!("SyncLens {} is available.", release.version);
        let mut rust = self.as_mut().rust_mut();
        rust.release = Some(release);
        rust.update = q(&update.to_string());
        rust.update_log = QString::default();
        self.as_mut().update_changed();
        self.as_mut().update_log_changed();
        self.set_update_status(&status);
    }

    /// Once per release.
    fn announce_update(mut self: Pin<&mut Self>, version: &str) {
        let known = self.settings.last_notified_version();
        if !self.settings.notifications() || known.as_deref() == Some(version) {
            return;
        }
        let mut rust = self.as_mut().rust_mut();
        rust.settings.set_last_notified_version(version);
        let qt = self.qt_thread();
        desktop::notify(
            &format!("SyncLens {version} is available"),
            &format!("You have {VERSION}. Click to see it in SyncLens."),
            ID,
            move |token| {
                let _ = qt.queue(move |backend| backend.show_default(token));
            },
        );
    }

    fn set_installing(mut self: Pin<&mut Self>, installing: bool) {
        self.as_mut().rust_mut().installing = installing;
        self.installing_changed();
    }

    fn install_update(mut self: Pin<&mut Self>) {
        let Some(version) = self.release.as_ref().map(|r| r.version.clone()) else {
            return;
        };
        if self.installing {
            return;
        }
        self.as_mut().set_installing(true);
        let installer = self.installer.clone();
        let qt = self.qt_thread();
        thread::spawn(move || {
            let result = installer.install(&version, |line| {
                let line = line.to_owned();
                let _ = qt.queue(move |backend| backend.set_update_status(&line));
            });
            let _ = qt.queue(move |backend| backend.update_finished(&version, result));
        });
    }

    fn update_finished(mut self: Pin<&mut Self>, version: &str, result: Result<(), String>) {
        self.as_mut().set_installing(false);
        let restarted = result.map(|()| self.installer.restart());
        let failure = match restarted {
            Ok(Ok(())) => return self.quit_requested(),
            Ok(Err(e)) => format!(
                "SyncLens {version} is installed, but could not restart ({e}). Quit SyncLens and \
                 start it again."
            ),
            Err(log) => {
                self.as_mut().rust_mut().update_log = q(&log);
                self.as_mut().update_log_changed();
                format!(
                    "Update failed: {}",
                    log.lines().next().unwrap_or("unknown error")
                )
            }
        };
        self.set_update_status(&failure);
    }
}
