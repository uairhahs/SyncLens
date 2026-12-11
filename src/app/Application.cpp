#include "Application.h"
#include "QuitOnSignal.h"
#include "SingleInstance.h"
#include "SyncInstance.h"
#include "UpdateChecker.h"
#include "UpdateInstaller.h"
#include "theme/ThemeManager.h"
#include "settings/SettingsManager.h"
#include "settings/CredentialStore.h"
#include "tray/TrayController.h"
#include "fs/LocalResilio.h"
#include "ui/InstanceManagerDialog.h"

#include <algorithm>

#include <QCommandLineParser>
#include <QDateTime>
#include <QFileInfo>
#include <QDesktopServices>
#include <QIcon>
#include <QMap>
#include <QMessageBox>
#include <QProgressDialog>
#include <QPushButton>
#include <QUrl>

namespace
{
constexpr int kUpdateIntervalMs = 24 * 60 * 60 * 1000;
// Delay the first automatic check so it doesn't compete with startup.
constexpr int kFirstUpdateCheckDelayMs = 60 * 1000;
// Tray notification target that opens the update prompt instead of a URL.
const QString kUpdateNotifyTarget = QStringLiteral("synclens:update");
// Tray notification target that opens an instance's window: prefix + id.
const QString kInstanceNotifyPrefix = QStringLiteral("synclens:instance:");
} // namespace

Application::Application(int &argc, char **argv)
    : QApplication(argc, argv)
{
    setApplicationName("SyncLens");
    setOrganizationName("SyncLens");
    setApplicationVersion(UpdateChecker::currentVersion());
    setQuitOnLastWindowClosed(false);
    // Use the theme's icon when present so icon themes can restyle it.
    setWindowIcon(QIcon::fromTheme("synclens", QIcon(":/icons/synclens.svg")));

    m_single = new SingleInstance(this);
    m_settings = new SettingsManager(this);

    // One tray icon for the whole app, whatever the number of instances.
    m_tray = new TrayController(this);
    auto forInstance = [this](void (SyncInstance::*fn)())
    {
        return [this, fn](const QString &id)
        {
            if (SyncInstance *inst = instanceById(id))
                (inst->*fn)();
        };
    };
    connect(m_tray, &TrayController::openWindowRequested,
            this, &Application::switchTo);
    connect(m_tray, &TrayController::refreshRequested,
            this, forInstance(&SyncInstance::refreshStatus));
    connect(m_tray, &TrayController::reconnectRequested,
            this, forInstance(&SyncInstance::reconnect));
    connect(m_tray, &TrayController::notificationClicked, this, [this](const QString &url)
            {
        if (url == kUpdateNotifyTarget)
            showUpdatePrompt(nullptr);
        else if (url.startsWith(kInstanceNotifyPrefix))
            switchTo(url.mid(kInstanceNotifyPrefix.size()));
        else
            QDesktopServices::openUrl(QUrl(url)); });
    connect(m_tray, &TrayController::quitRequested,
            this, &QApplication::quit);

    m_themes = new ThemeManager(this);
    connect(m_settings, &SettingsManager::themeChanged, this, [this]()
            { applyTheme(); });
    connect(m_themes, &ThemeManager::filesChanged, this, [this]()
            { applyTheme(); });

    m_updateChecker = new UpdateChecker(this);
    connect(m_updateChecker, &UpdateChecker::updateAvailable,
            this, &Application::onUpdateAvailable);
    connect(m_updateChecker, &UpdateChecker::upToDate,
            this, &Application::onUpToDate);
    connect(m_updateChecker, &UpdateChecker::failed,
            this, &Application::onUpdateCheckFailed);
    m_updateInstaller = new UpdateInstaller(this);
    m_updateTimer.setSingleShot(true);
    connect(&m_updateTimer, &QTimer::timeout, this, [this]()
            {
        if (m_settings->checkForUpdates())
        {
            m_settings->setLastUpdateCheck(QDateTime::currentDateTimeUtc());
            m_updateChecker->check();
        }
        scheduleUpdateCheck(); });
}

Application::~Application()
{
    qDeleteAll(m_instances);
}

int Application::run()
{
    // File manager actions (resources/fm) start SyncLens with one of these.
    // parse(), not process(): Chromium switches also arrive on the command
    // line and must not be refused as unknown options.
    QCommandLineParser parser;
    parser.setApplicationDescription(tr("Desktop app for the Resilio Sync WebUI."));
    const QCommandLineOption help = parser.addHelpOption();
    const QCommandLineOption version = parser.addVersionOption();
    const QList<QCommandLineOption> fileActions = {
        {QStringLiteral("share"), tr("Open Resilio's share dialog for the synced folder holding <path>."), tr("path")},
        {QStringLiteral("show"), tr("Show the synced folder holding <path>."), tr("path")},
        {QStringLiteral("add"), tr("Start adding <path> to Resilio Sync."), tr("path")},
        // In a selective sync folder, as in Resilio's own file browser:
        {QStringLiteral("sync"), tr("Sync <path> to this device."), tr("path")},
        {QStringLiteral("remove-local"), tr("Remove <path> from this device; other devices keep it."), tr("path")},
        {QStringLiteral("remove-all"), tr("Remove <path> from all devices (asks first)."), tr("path")},
    };
    parser.addOptions(fileActions);
    parser.parse(arguments());
    if (parser.isSet(help))
        parser.showHelp();
    if (parser.isSet(version))
        parser.showVersion();
    QString requestAction, requestPath;
    for (const QCommandLineOption &opt : fileActions)
    {
        if (parser.isSet(opt))
        {
            requestAction = opt.names().constFirst();
            // Absolute here: a running copy has another working directory.
            requestPath = QFileInfo(parser.value(opt)).absoluteFilePath();
            break;
        }
    }
    m_single->setFileRequest(requestAction, requestPath);

    // Another copy is already running: it has been asked to show its window,
    // and to carry out the file request, if any.
    if (!m_single->claim())
        return 0;
    new QuitOnSignal(this);
    m_settings->refreshAutostartEntry();
    connect(m_single, &SingleInstance::activationRequested, this, [this](const QString &token)
            {
        // On Wayland a window may only take focus with the launcher's token;
        // Qt reads it from the environment when the window activates.
        if (!token.isEmpty())
            qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
        switchTo(m_settings->defaultInstanceId()); });
    connect(m_single, &SingleInstance::fileRequested,
            this, &Application::handleFileRequest);

    createInstances();
    syncTrayInstances();
    m_tray->show();
    applyTheme(true);
    for (SyncInstance *inst : std::as_const(m_instances))
        inst->start();
    if (!m_settings->startMinimized())
        switchTo(m_settings->defaultInstanceId());
    if (!requestAction.isEmpty())
        handleFileRequest(requestAction, requestPath);
    scheduleUpdateCheck();
    return exec();
}

SyncInstance *Application::addInstance(const InstanceConfig &cfg)
{
    auto *inst = new SyncInstance(cfg, m_settings);
    connect(inst, &SyncInstance::manageInstancesRequested,
            this, &Application::onManageInstancesRequested);
    connect(inst, &SyncInstance::checkForUpdatesRequested,
            this, &Application::onCheckForUpdatesRequested);
    connect(inst, &SyncInstance::healthStateChanged,
            m_tray, &TrayController::updateState);
    // Answers to file manager actions; shown even with notifications off,
    // since the user just asked for the action.
    connect(inst, &SyncInstance::notificationRequested, this,
            [this](const QString &id, const QString &title, const QString &message)
            { m_tray->notify(title, message, kInstanceNotifyPrefix + id); });
    connect(inst, &SyncInstance::configChanged,
            this, &Application::syncTrayInstances);
    return inst;
}

SyncInstance *Application::instanceById(const QString &id) const
{
    for (SyncInstance *inst : m_instances)
    {
        if (inst->config().id == id)
            return inst;
    }
    return nullptr;
}

void Application::handleFileRequest(const QString &action, const QString &path)
{
    // Resilio adds folders; the file manager menu also offers this on files.
    if (action == QLatin1String("add") && !QFileInfo(path).isDir())
    {
        auto *box = new QMessageBox(QMessageBox::Information, tr("Add to Resilio Sync"),
                                    tr("Resilio Sync adds folders. Choose the folder that holds %1 instead.")
                                        .arg(QFileInfo(path).fileName()));
        box->setAttribute(Qt::WA_DeleteOnClose);
        box->open();
        return;
    }

    // Resilio's own file browser does this without asking; from a file
    // manager menu it is too easy to pick by mistake. The dialog does not
    // block (no exec()): this runs from the single-instance socket's handler,
    // and a nested event loop there lets the socket be deleted under it.
    if (action == QLatin1String("remove-all"))
    {
        auto *ask = new QMessageBox(QMessageBox::Warning, tr("Remove from All Devices"),
                                    tr("Remove \u201c%1\u201d from all devices?").arg(QFileInfo(path).fileName()),
                                    QMessageBox::Cancel);
        ask->setAttribute(Qt::WA_DeleteOnClose);
        ask->setInformativeText(tr("Resilio Sync will delete %1 on every device that syncs this folder.")
                                    .arg(path));
        QPushButton *remove = ask->addButton(tr("Remove from All Devices"), QMessageBox::DestructiveRole);
        ask->setDefaultButton(QMessageBox::Cancel);
        connect(ask, &QMessageBox::finished, this, [this, ask, remove, action, path]()
                {
            if (ask->clickedButton() == remove)
                runOnLocalInstance(action, path); });
        ask->open();
        return;
    }
    runOnLocalInstance(action, path);
}

void Application::runOnLocalInstance(const QString &action, const QString &path)
{
    // A path from the file manager means something only to a Resilio Sync on
    // this computer. Prefer the default instance when more than one is.
    QList<SyncInstance *> order = m_instances;
    std::stable_partition(order.begin(), order.end(), [this](SyncInstance *inst)
                          { return inst->config().id == m_settings->defaultInstanceId(); });
    for (SyncInstance *inst : std::as_const(order))
    {
        if (LocalResilio::isServedLocally(QUrl(inst->config().url)))
        {
            // Selective sync actions answer with a notification; the others
            // show something in the window.
            static const QStringList kQuiet = {QStringLiteral("sync"), QStringLiteral("remove-local"),
                                               QStringLiteral("remove-all")};
            if (!kQuiet.contains(action))
                switchTo(inst->config().id);
            inst->runFileRequest(action, path);
            return;
        }
    }

    switchTo(m_settings->defaultInstanceId());
    auto *box = new QMessageBox(QMessageBox::Information, tr("SyncLens"),
                                tr("No Resilio Sync running on this computer is set up in SyncLens, "
                                   "so SyncLens cannot open %1.\n\n"
                                   "Start Resilio Sync, or add it under Menu > Manage Instances.")
                                    .arg(path));
    box->setAttribute(Qt::WA_DeleteOnClose);
    box->open();
}

void Application::switchTo(const QString &id)
{
    SyncInstance *target = instanceById(id);
    if (!target)
        return;
    for (SyncInstance *inst : std::as_const(m_instances))
    {
        if (inst != target)
            inst->hideWindow();
    }
    target->showWindow();
}

void Application::syncTrayInstances()
{
    QList<TrayController::Entry> entries;
    for (SyncInstance *inst : std::as_const(m_instances))
        entries.append({inst->config().id, inst->config().name, inst->healthState()});
    m_tray->setInstances(entries);
    m_tray->setDefaultInstance(m_settings->defaultInstanceId());
}

void Application::createInstances()
{
    const QList<InstanceConfig> configs = m_settings->instances();
    for (const InstanceConfig &cfg : configs)
        m_instances.append(addInstance(cfg));
}

void Application::onManageInstancesRequested()
{
    // Guard: only one dialog at a time. All MainWindows share the same slot,
    // so two windows could otherwise open conflicting dialogs simultaneously.
    if (m_manageDialogOpen)
        return;
    m_manageDialogOpen = true;
    // Preselect the instance whose window asked, so OK alone stays put.
    const auto *caller = qobject_cast<SyncInstance *>(sender());
    InstanceManagerDialog dlg(m_settings, caller ? caller->config().id : QString());
    if (dlg.exec() == QDialog::Accepted)
    {
        m_settings->setDefaultInstanceId(dlg.defaultId());
        applyInstanceChanges(dlg.result());
        // Switch to the highlighted instance. Done after applying, as a
        // newly added instance only exists from here on.
        if (instanceById(dlg.selectedId()))
            switchTo(dlg.selectedId());
    }
    m_manageDialogOpen = false;
}

void Application::applyInstanceChanges(const QList<InstanceConfig> &newList)
{
    m_settings->setInstances(newList);

    // Build a lookup of current instances by id.
    QMap<QString, SyncInstance *> existing;
    for (SyncInstance *inst : std::as_const(m_instances))
        existing.insert(inst->config().id, inst);

    QList<SyncInstance *> updated;
    for (const InstanceConfig &cfg : newList)
    {
        if (existing.contains(cfg.id))
        {
            SyncInstance *inst = existing.take(cfg.id);
            inst->applyConfig(cfg);
            updated.append(inst);
        }
        else
        {
            SyncInstance *inst = addInstance(cfg);
            if (!m_themeScript.isEmpty())
                inst->setThemeScript(m_themeScript);
            inst->start(); // shown only if switched to
            updated.append(inst);
        }
    }

    // Destroy instances that were removed, and forget their saved login
    // unless another instance still uses the same URL.
    for (SyncInstance *inst : std::as_const(existing))
    {
        const QString url = inst->config().url;
        const bool stillUsed = std::any_of(newList.cbegin(), newList.cend(),
                                           [&url](const InstanceConfig &c)
                                           { return c.url == url; });
        if (!stillUsed)
            CredentialStore::clear(url);
    }
    qDeleteAll(existing);

    m_instances = updated;
    syncTrayInstances();
}

// ---- WebUI theme ----------------------------------------------------------

void Application::applyTheme(bool force)
{
    // File watch events also fire for unrelated writes in the config dir
    // (settings, window geometry), so only push a script that changed.
    const QString script = ThemeManager::script(m_settings->theme());
    if (!force && script == m_themeScript)
        return;
    m_themeScript = script;
    for (SyncInstance *inst : std::as_const(m_instances))
        inst->setThemeScript(script);
}

// ---- Update checks --------------------------------------------------------

void Application::scheduleUpdateCheck()
{
    // Check once a day, counting from the last check so restarting SyncLens
    // doesn't trigger one every time.
    qint64 wait = kFirstUpdateCheckDelayMs;
    const QDateTime last = m_settings->lastUpdateCheck();
    if (last.isValid())
    {
        const qint64 due = last.msecsTo(QDateTime::currentDateTimeUtc());
        wait = qMax<qint64>(kFirstUpdateCheckDelayMs, kUpdateIntervalMs - due);
    }
    m_updateTimer.start(int(qMin<qint64>(wait, kUpdateIntervalMs)));
}

void Application::onCheckForUpdatesRequested(QWidget *parent)
{
    m_interactiveCheck = true;
    m_interactiveParent = parent;
    m_settings->setLastUpdateCheck(QDateTime::currentDateTimeUtc());
    m_updateChecker->check();
}

void Application::onUpdateAvailable(const QString &version, const QString &url)
{
    m_updateVersion = version;
    m_updateUrl = url;
    if (m_interactiveCheck)
    {
        m_interactiveCheck = false;
        showUpdatePrompt(m_interactiveParent);
        return;
    }

    // Automatic check: notify once per release, from the tray icon.
    if (!m_settings->notificationsEnabled() || m_instances.isEmpty() ||
        m_settings->lastNotifiedVersion() == version)
        return;
    m_settings->setLastNotifiedVersion(version);
    const bool canInstall = m_updateInstaller->canInstall();
    m_tray->notify(
        tr("SyncLens %1 is available").arg(version),
        canInstall ? tr("You have %1. Click to update.").arg(UpdateChecker::currentVersion())
                   : tr("You have %1. Click to open the release page.")
                         .arg(UpdateChecker::currentVersion()),
        canInstall ? kUpdateNotifyTarget : url);
}

void Application::showUpdatePrompt(QWidget *parent)
{
    if (m_updateVersion.isEmpty() || m_updateInstaller->isRunning())
        return;

    QMessageBox box(QMessageBox::Information, tr("Update available"),
                    tr("SyncLens %1 is available (you have %2).")
                        .arg(m_updateVersion, UpdateChecker::currentVersion()),
                    QMessageBox::NoButton, parent);
    QPushButton *update = nullptr;
    if (m_updateInstaller->canInstall())
    {
        update = box.addButton(tr("Update Now"), QMessageBox::AcceptRole);
        if (m_updateInstaller->kind() == UpdateInstaller::Kind::Arch)
            box.setInformativeText(tr("Installing the Arch package asks for your password."));
    }
    else
    {
        box.setInformativeText(
            m_updateInstaller->unsupportedReason() + QLatin1Char(' ') +
            tr("Or run the install script from a terminal:\n\n"
               "curl -fsSL https://github.com/uairhahs/SyncLens/releases/latest/download/install.sh | bash"));
        box.setTextInteractionFlags(Qt::TextSelectableByMouse);
    }
    QPushButton *notes = box.addButton(tr("Release Notes"), QMessageBox::ActionRole);
    box.addButton(QMessageBox::Close);
    box.setDefaultButton(update ? update : notes);
    box.exec();

    if (update && box.clickedButton() == update)
        installUpdate(parent);
    else if (box.clickedButton() == notes)
        QDesktopServices::openUrl(QUrl(m_updateUrl));
}

void Application::installUpdate(QWidget *parentWidget)
{
    const QString version = m_updateVersion;
    // Either may be gone by the time the install finishes.
    const QPointer<QWidget> parent = parentWidget;
    const QPointer<QProgressDialog> progress = new QProgressDialog(parentWidget);
    progress->setWindowTitle(tr("Updating SyncLens"));
    progress->setLabelText(tr("Updating SyncLens to %1...").arg(version));
    progress->setRange(0, 0);
    progress->setCancelButton(nullptr);
    progress->setMinimumDuration(0);
    progress->setWindowModality(Qt::ApplicationModal);
    progress->setAttribute(Qt::WA_DeleteOnClose);
    progress->setMinimumWidth(420);
    progress->show();

    auto *outputConn = new QMetaObject::Connection;
    auto *doneConn = new QMetaObject::Connection;
    *outputConn = connect(m_updateInstaller, &UpdateInstaller::output, progress,
                          [progress, version](const QString &line)
                          { if (progress) progress->setLabelText(tr("Updating SyncLens to %1...\n\n%2").arg(version, line)); });
    *doneConn = connect(m_updateInstaller, &UpdateInstaller::finished, this,
                        [this, progress, parent, version, outputConn, doneConn](bool ok, const QString &log)
                        {
        disconnect(*outputConn);
        disconnect(*doneConn);
        delete outputConn;
        delete doneConn;
        if (progress)
            progress->close();

        if (!ok)
        {
            QMessageBox box(QMessageBox::Warning, tr("Update failed"),
                            tr("SyncLens %1 was not installed.").arg(version),
                            QMessageBox::Close, parent);
            box.setInformativeText(log.section(QLatin1Char('\n'), 0, 0));
            box.setDetailedText(log);
            box.exec();
            return;
        }

        QMessageBox box(QMessageBox::Information, tr("Update installed"),
                        tr("SyncLens %1 is installed. Restart SyncLens to use it.").arg(version),
                        QMessageBox::NoButton, parent);
        QPushButton *restart = box.addButton(tr("Restart Now"), QMessageBox::AcceptRole);
        box.addButton(tr("Later"), QMessageBox::RejectRole);
        box.setDefaultButton(restart);
        box.exec();
        if (box.clickedButton() == restart)
            m_updateInstaller->restartApp(); });

    m_updateInstaller->install(version);
}

void Application::onUpToDate(const QString &latest)
{
    if (!m_interactiveCheck)
        return;
    m_interactiveCheck = false;
    QMessageBox::information(m_interactiveParent, tr("No updates"),
                             tr("SyncLens %1 is the latest version.")
                                 .arg(UpdateChecker::currentVersion()));
    Q_UNUSED(latest);
}

void Application::onUpdateCheckFailed(const QString &error)
{
    // Automatic checks fail silently; they will retry tomorrow.
    if (!m_interactiveCheck)
        return;
    m_interactiveCheck = false;
    QMessageBox::warning(m_interactiveParent, tr("Update check failed"),
                         tr("Could not check for updates:\n%1").arg(error));
}
