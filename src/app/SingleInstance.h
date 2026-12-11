#pragma once

#include <QObject>
#include <QByteArray>
#include <QList>
#include <QString>

#include <memory>

class QLocalServer;
class QLockFile;

// Keeps one SyncLens per user. The first copy holds a lock file and listens on
// a local socket in the runtime directory; a later copy asks it to show its
// window and exits, so launching from the menu, autostart and the systemd
// service can't stack up tray icons.
class SingleInstance : public QObject
{
    Q_OBJECT
public:
    explicit SingleInstance(QObject *parent = nullptr);
    ~SingleInstance() override;

    // True if this process is the first copy and now holds the lock. False if
    // another copy is running; it has then been asked to show its window, and
    // to carry out the file request given to setFileRequest, if any.
    bool claim();

    // A file manager action this launch was started for (--share, --show,
    // --add); sent to a running copy by claim().
    void setFileRequest(const QString &action, const QString &path);

signals:
    // A later launch asked for the window. Carries that launch's Wayland
    // activation token, if it had one, so the window may take focus.
    void activationRequested(const QString &activationToken);
    // A later launch was started for a file manager action.
    void fileRequested(const QString &action, const QString &path);

private:
    void listen();
    void handleLines(const QList<QByteArray> &lines);
    void notifyRunningCopy() const;

    QString m_socketPath;
    QString m_requestAction;
    QString m_requestPath;
    std::unique_ptr<QLockFile> m_lock;
    QLocalServer *m_server = nullptr;
};
