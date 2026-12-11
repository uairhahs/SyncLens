#include "FileBridge.h"

#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDesktopServices>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QUrl>
#include <QWidget>

FileBridge::FileBridge(std::function<bool()> isLocal, QWidget *dialogParent,
                       QObject *parent)
    : QObject(parent), m_isLocal(std::move(isLocal)), m_dialogParent(dialogParent)
{
}

bool FileBridge::openPath(const QString &path)
{
    if (!m_isLocal())
        return false;
    const QFileInfo fi(path);
    if (!fi.isAbsolute() || !fi.exists())
        return false;
    const QString target = fi.canonicalFilePath();

    if (fi.isDir())
        return QDesktopServices::openUrl(QUrl::fromLocalFile(target));

    // A file is shown selected in its folder, as Explorer's "show in folder"
    // does, through the freedesktop FileManager1 interface (Dolphin,
    // Nautilus, Nemo, Thunar and others). Without one, open the folder.
    const QString folder = fi.absolutePath();
    QDBusMessage call = QDBusMessage::createMethodCall(
        QStringLiteral("org.freedesktop.FileManager1"),
        QStringLiteral("/org/freedesktop/FileManager1"),
        QStringLiteral("org.freedesktop.FileManager1"),
        QStringLiteral("ShowItems"));
    call << QStringList{QUrl::fromLocalFile(target).toString()} << QString();
    auto *watcher = new QDBusPendingCallWatcher(
        QDBusConnection::sessionBus().asyncCall(call), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this,
            [folder](QDBusPendingCallWatcher *w)
            {
                if (QDBusPendingReply<>(*w).isError())
                    QDesktopServices::openUrl(QUrl::fromLocalFile(folder));
                w->deleteLater();
            });
    return true;
}

void FileBridge::notify(const QString &title, const QString &message)
{
    emit notificationRequested(title, message);
}

void FileBridge::choosePaths(int requestId, bool folders, bool multiple,
                             const QString &startDir)
{
    if (!m_isLocal())
    {
        emit pathsChosen(requestId, {});
        return;
    }
    auto *dlg = new QFileDialog(m_dialogParent);
    dlg->setAttribute(Qt::WA_DeleteOnClose);
    dlg->setWindowTitle(folders ? tr("Choose a Folder") : tr("Choose Files"));
    if (QFileInfo(startDir).isDir())
        dlg->setDirectory(startDir);
    if (folders)
    {
        dlg->setFileMode(QFileDialog::Directory);
        dlg->setOption(QFileDialog::ShowDirsOnly);
    }
    else
    {
        dlg->setFileMode(multiple ? QFileDialog::ExistingFiles : QFileDialog::ExistingFile);
    }
    connect(dlg, &QFileDialog::finished, this, [this, dlg, requestId](int result)
            {
        QStringList paths;
        if (result == QDialog::Accepted)
            for (const QString &p : dlg->selectedFiles())
                paths.append(QDir::cleanPath(p));
        emit pathsChosen(requestId, paths); });
    dlg->open();
}
