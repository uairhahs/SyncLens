#pragma once

#include <QObject>
#include <QPointer>
#include <QStringList>
#include <functional>

class QWidget;

// The native side of the WebUI's desktop hooks (btasync.openpath and the
// folder and file pickers), published to the page over QWebChannel as
// "synclensFs". It is only published for an instance served by Resilio Sync
// on this machine, and every call checks that again through isLocal, so a
// page that changes origin or an rslsync that stops being local gets nothing.
class FileBridge : public QObject
{
    Q_OBJECT
public:
    FileBridge(std::function<bool()> isLocal, QWidget *dialogParent,
               QObject *parent = nullptr);

    // Opens a folder in the file manager, or shows a file selected in it.
    // Never opens or runs a file. False when the path does not exist here.
    Q_INVOKABLE bool openPath(const QString &path);

    // Shows the system file dialog without blocking; the answer arrives as
    // pathsChosen(requestId, paths), with no paths when cancelled.
    Q_INVOKABLE void choosePaths(int requestId, bool folders, bool multiple,
                                 const QString &startDir);

    // Desktop notification about a file manager action, so an action run
    // from the file manager gets an answer without bringing SyncLens forward.
    Q_INVOKABLE void notify(const QString &title, const QString &message);

signals:
    void pathsChosen(int requestId, const QStringList &paths);
    void notificationRequested(const QString &title, const QString &message);

private:
    std::function<bool()> m_isLocal;
    QPointer<QWidget> m_dialogParent;
};
