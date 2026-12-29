//! `Backend`, the QML singleton through which the window reaches the core.

use std::pin::Pin;
use std::thread;
use std::time::Instant;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use ksni::blocking::{Handle, TrayMethods};
use synclens_core::crash::CrashLimiter;
use synclens_core::health::{Health, Monitor};
use synclens_core::links::{self, LinkAction};
use synclens_core::settings::{self, Instance, Settings};
use synclens_core::{login, theme};

use crate::tray::{Event, SyncTray};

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
        #[qproperty(QString, instance_id, READ, CONSTANT)]
        #[qproperty(QString, title, READ, CONSTANT)]
        #[qproperty(QString, url, READ, CONSTANT)]
        #[qproperty(QString, theme_script, READ, CONSTANT)]
        /// "unknown", "running", "stopped" or "unreachable".
        #[qproperty(QString, health, READ, NOTIFY)]
        type Backend = super::BackendRust;

        /// Starts the health checks and shows the tray icon.
        #[qinvokable]
        fn start(self: Pin<&mut Backend>);

        #[qinvokable]
        fn probe_now(self: &Backend);

        /// Whether to reload after the page's process died.
        #[qinvokable]
        fn page_crashed(self: Pin<&mut Backend>) -> bool;

        /// Forgets earlier crashes, once the user asks for a new page.
        #[qinvokable]
        fn reset_crashes(self: Pin<&mut Backend>);

        /// "load", "open" (on the desktop) or "drop".
        #[qinvokable]
        fn link_action(self: &Backend, url: &QString, main_frame: bool, clicked: bool) -> QString;

        /// The same for a link that asked for a new window.
        #[qinvokable]
        fn new_window_action(self: &Backend, url: &QString) -> QString;

        #[qinvokable]
        fn login_key(self: &Backend, request_url: &QString) -> QString;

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

        #[qsignal]
        fn open_requested(self: Pin<&mut Backend>);

        #[qsignal]
        fn reconnect_requested(self: Pin<&mut Backend>);

        #[qsignal]
        fn quit_requested(self: Pin<&mut Backend>);
    }

    impl cxx_qt::Threading for Backend {}
}

pub struct BackendRust {
    instance_id: QString,
    title: QString,
    url: QString,
    theme_script: QString,
    health: QString,
    instance: Instance,
    settings: Settings,
    crashes: CrashLimiter,
    monitor: Option<Monitor>,
    tray: Option<Handle<SyncTray>>,
}

impl Default for BackendRust {
    fn default() -> Self {
        let config_dir = settings::config_dir();
        let settings = Settings::load(&config_dir);
        let instance = settings.default_instance();
        let title = match instance.name.as_str() {
            "" | "Default" => "SyncLens".to_owned(),
            name => format!("SyncLens - {name}"),
        };
        Self {
            instance_id: QString::from(&instance.id),
            title: QString::from(&title),
            url: QString::from(&instance.url),
            theme_script: QString::from(&theme::script(settings.theme(), &config_dir)),
            health: health_name(Health::Unknown),
            instance,
            settings,
            crashes: CrashLimiter::default(),
            monitor: None,
            tray: None,
        }
    }
}

fn health_name(health: Health) -> QString {
    QString::from(&health.label().to_lowercase())
}

fn action_name(action: LinkAction) -> QString {
    QString::from(match action {
        LinkAction::Load => "load",
        LinkAction::OpenExternally => "open",
        LinkAction::Drop => "drop",
    })
}

impl qobject::Backend {
    fn start(mut self: Pin<&mut Self>) {
        if self.monitor.is_some() {
            return;
        }
        let thread = self.qt_thread();
        let tray = SyncTray {
            name: self.instance.name.clone(),
            health: Health::Unknown,
            send: Box::new(move |event| {
                // Fails only while the app is quitting.
                let _ = thread.queue(move |backend| backend.tray_event(event));
            }),
        };
        // At login the desktop's tray may start after us, so wait for it.
        let tray = tray
            .assume_sni_available(true)
            .spawn()
            .inspect_err(|e| eprintln!("SyncLens: no tray icon: {e}"))
            .ok();

        let thread = self.qt_thread();
        let monitor = Monitor::start(
            self.instance.url.clone(),
            self.settings.health_interval(),
            move |health| {
                let _ = thread.queue(move |backend| backend.health_changed_to(health));
            },
        );
        let mut rust = self.as_mut().rust_mut();
        rust.tray = tray;
        rust.monitor = Some(monitor);
    }

    fn health_changed_to(mut self: Pin<&mut Self>, health: Health) {
        if let Some(tray) = &self.tray {
            tray.update(|tray| tray.health = health);
        }
        self.as_mut().rust_mut().health = health_name(health);
        self.health_changed();
    }

    fn tray_event(self: Pin<&mut Self>, event: Event) {
        match event {
            Event::Open(token) => {
                if let Some(token) = token {
                    // SAFETY: on the GUI thread, which is where Qt's Wayland
                    // plugin reads this. Qt's own tray icon sets it this way.
                    unsafe { std::env::set_var("XDG_ACTIVATION_TOKEN", token) };
                }
                self.open_requested();
            }
            Event::Reconnect => self.reconnect_requested(),
            Event::Quit => self.quit_requested(),
        }
    }

    fn probe_now(&self) {
        if let Some(monitor) = &self.monitor {
            monitor.probe_now();
        }
    }

    fn page_crashed(self: Pin<&mut Self>) -> bool {
        self.rust_mut().crashes.should_reload(Instant::now())
    }

    fn reset_crashes(self: Pin<&mut Self>) {
        self.rust_mut().crashes.reset();
    }

    fn link_action(&self, url: &QString, main_frame: bool, clicked: bool) -> QString {
        action_name(links::navigation(
            &self.instance.url,
            &url.to_string(),
            main_frame,
            clicked,
        ))
    }

    fn new_window_action(&self, url: &QString) -> QString {
        action_name(links::external(&url.to_string()))
    }

    fn login_key(&self, request_url: &QString) -> QString {
        QString::from(&login::key(&self.instance.url, &request_url.to_string()))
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
                backend.login_loaded(
                    &QString::from(&key),
                    login.is_some(),
                    &QString::from(username),
                    &QString::from(password),
                );
            });
        });
    }
}
