#pragma once

#include <QNetworkAccessManager>
#include <QObject>
#include <QPointer>
#include <QString>

class QProcess;
class QTemporaryDir;

// Updates SyncLens in place by running the release's install.sh, the same
// script users pipe into bash, without a terminal. Only for copies that
// script installed: the Arch package (root through pkexec) or the per-user
// install in ~/.local. Nix and source builds update the way they were built.
class UpdateInstaller : public QObject
{
    Q_OBJECT
public:
    enum class Kind
    {
        Unsupported,
        Arch,
        User,
    };

    explicit UpdateInstaller(QObject *parent = nullptr);
    ~UpdateInstaller() override;

    Kind kind() const { return m_kind; }
    bool canInstall() const { return m_kind != Kind::Unsupported; }
    // Why this copy can't update itself, for the update dialog.
    QString unsupportedReason() const { return m_reason; }
    bool isRunning() const { return m_running; }

    // `version` without the leading "v".
    void install(const QString &version);

    // Quit and start the installed binary: through systemd when SyncLens runs
    // as the user service, otherwise once this process has exited.
    void restartApp();

signals:
    void output(const QString &line);
    void finished(bool ok, const QString &log);

private:
    void runScript(const QString &version, const QByteArray &script);
    void finish(bool ok, const QString &message = QString());

    Kind m_kind = Kind::Unsupported;
    QString m_reason;
    // The binary's path, read at startup: once an update replaces it,
    // /proc/self/exe names a deleted file.
    QString m_exe;
    bool m_running = false;
    QString m_log;
    QNetworkAccessManager m_nam;
    QPointer<QProcess> m_proc;
    QTemporaryDir *m_tmp = nullptr;
};
