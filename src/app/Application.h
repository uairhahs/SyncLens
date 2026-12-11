#pragma once

#include <QApplication>
#include <QList>
#include <QPointer>
#include <QTimer>
#include "settings/SettingsManager.h"

class SingleInstance;
class SyncInstance;
class UpdateChecker;
class UpdateInstaller;
class ThemeManager;
class TrayController;

class Application : public QApplication
{
    Q_OBJECT
public:
    Application(int &argc, char **argv);
    ~Application() override;

    int run();

private:
    void createInstances();
    SyncInstance *addInstance(const InstanceConfig &cfg);
    void applyInstanceChanges(const QList<InstanceConfig> &newList);
    void onManageInstancesRequested();
    SyncInstance *instanceById(const QString &id) const;
    // Show this instance's window and close the others to the tray.
    void switchTo(const QString &id);
    // A file manager action (--share, --show, --add PATH), from this launch
    // or a later one: run it in the instance served from this computer.
    void handleFileRequest(const QString &action, const QString &path);
    void runOnLocalInstance(const QString &action, const QString &path);
    void syncTrayInstances();

    void applyTheme(bool force = false);

    void scheduleUpdateCheck();
    void onCheckForUpdatesRequested(QWidget *parent);
    void onUpdateAvailable(const QString &version, const QString &url);
    void onUpToDate(const QString &latest);
    void onUpdateCheckFailed(const QString &error);
    // Offer the update found by the last check: install it in place when
    // this copy can, otherwise point at the release page.
    void showUpdatePrompt(QWidget *parent);
    void installUpdate(QWidget *parent);

    SingleInstance *m_single;
    SettingsManager *m_settings;
    QList<SyncInstance *> m_instances;
    TrayController *m_tray;
    bool m_manageDialogOpen = false;

    ThemeManager *m_themes;
    QString m_themeScript; // last script sent to the instances

    UpdateChecker *m_updateChecker;
    UpdateInstaller *m_updateInstaller;
    // The newer release the last check found.
    QString m_updateVersion;
    QString m_updateUrl;
    QTimer m_updateTimer;
    // Set while a check started from the Help menu is in flight, so its
    // result is shown in a dialog rather than as a notification.
    bool m_interactiveCheck = false;
    QPointer<QWidget> m_interactiveParent;
};
